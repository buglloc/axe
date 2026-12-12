//! Job management

use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::fmt::Display;
use std::sync::{Arc, Weak};

use futures::{FutureExt, StreamExt, stream::FuturesUnordered};

use crate::ExecutionResult;
use crate::error;
use crate::openfiles::OpenFile;
use crate::processes;
use crate::sys;
use crate::tasks;
use crate::trace_categories;
use crate::traps;

pub(crate) type JobResult = (Job, Result<ExecutionResult, error::Error>);

/// Manages the jobs that are currently managed by the shell.
#[derive(Default)]
pub struct JobManager {
    /// The jobs that are currently managed by the shell.
    pub jobs: Vec<Job>,
    next_job_id: usize,
    /// PID reported for the most recently launched asynchronous job.
    last_background_pid: Option<sys::process::ProcessId>,
    /// Job ID used when an asynchronous list has no separate operating-system process.
    last_background_job_id: Option<usize>,
    process_substitutions: Vec<ProcessSubstitution>,
}

struct ProcessSubstitution {
    endpoint: Weak<dyn Send + Sync>,
    task: tasks::TaskHandle<()>,
}

/// Represents a task that is part of a job.
pub enum JobTask {
    /// An external process.
    External(processes::ChildProcess),
    /// An internal asynchronous task.
    Internal(tasks::TaskHandle<Result<ExecutionResult, error::Error>>),
}

/// Represents the result of waiting on a job task.
pub enum JobTaskWaitResult {
    /// The task has completed.
    Completed(ExecutionResult),
    /// The task was stopped.
    Stopped,
}

impl JobTask {
    /// Returns whether the task is an external process.
    pub const fn is_external(&self) -> bool {
        matches!(self, Self::External(_))
    }

    /// Waits for the task to complete. Returns the result of the wait.
    pub async fn wait(&mut self) -> Result<JobTaskWaitResult, error::Error> {
        match self {
            Self::External(process) => {
                let wait_result = process.wait().await?;
                match wait_result {
                    processes::ProcessWaitResult::Completed(result) => {
                        Ok(JobTaskWaitResult::Completed(result))
                    }
                    processes::ProcessWaitResult::Stopped => Ok(JobTaskWaitResult::Stopped),
                }
            }
            Self::Internal(handle) => Ok(JobTaskWaitResult::Completed(handle.await??)),
        }
    }

    async fn wait_for_exit(&mut self) -> Result<ExecutionResult, error::Error> {
        match self {
            Self::External(process) => process.wait_for_exit().await,
            Self::Internal(handle) => handle.await?,
        }
    }

    /// Polls the task for completion. Returns `Some(result)` if the task has completed,
    /// or `None` if it is still running. The result is the execution result of the task.
    /// Failed tasks are complete and must not be polled again.
    fn poll(&mut self) -> Option<Result<ExecutionResult, error::Error>> {
        match self {
            Self::External(process) => process.poll(),
            Self::Internal(handle) => handle.now_or_never().map(|result| result?),
        }
    }
}

impl JobManager {
    /// Returns a new job manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a job to the job manager and marks it as the current job;
    /// returns an immutable reference to the job.
    ///
    /// # Arguments
    ///
    /// * `job` - The job to add.
    #[allow(
        clippy::missing_panics_doc,
        reason = "push() guarantees the vector length is >= 1"
    )]
    pub fn add_as_current(&mut self, mut job: Job) -> &Job {
        for existing in &mut self.jobs {
            existing.annotation = if existing.is_current() {
                JobAnnotation::Previous
            } else {
                JobAnnotation::None
            };
        }

        self.next_job_id += 1;
        job.id = self.next_job_id;
        job.annotation = JobAnnotation::Current;
        self.jobs.push(job);

        #[allow(clippy::unwrap_used, reason = "we just pushed an element")]
        self.jobs.last().unwrap()
    }
    /// Adds an asynchronous job and records the identifier exposed through `$!`.
    pub(crate) fn add_as_current_background(&mut self, job: Job) -> &Job {
        self.last_background_pid = None;
        self.last_background_job_id = Some(self.next_job_id + 1);
        self.add_as_current(job)
    }

    pub(crate) fn set_background_pid(&mut self, pid: Option<sys::process::ProcessId>) {
        if let Some(job) = self.jobs.last_mut()
            && Some(job.id) == self.last_background_job_id
        {
            job.representative_pid = pid;
            self.last_background_pid = pid;
        }
    }

    /// Returns the PID of the most recently launched asynchronous job.
    pub const fn last_background_pid(&self) -> Option<sys::process::ProcessId> {
        self.last_background_pid
    }

    /// Returns the shell job ID used when the asynchronous job has no process ID.
    pub const fn last_background_job_id(&self) -> Option<usize> {
        self.last_background_job_id
    }

    #[cfg(all(unix, feature = "serde"))]
    pub(crate) const fn restore_background_cursor(
        &mut self,
        pid: Option<sys::process::ProcessId>,
        job_id: Option<usize>,
    ) {
        self.last_background_pid = pid;
        self.last_background_job_id = job_id;
    }

    /// Resolves a process ID to its managed job.
    pub fn resolve_process_id(&mut self, pid: sys::process::ProcessId) -> Option<&mut Job> {
        self.jobs
            .iter_mut()
            .find(|job| job.representative_pid() == Some(pid))
    }

    /// Returns the current job, if there is one.
    pub fn current_job(&self) -> Option<&Job> {
        self.jobs
            .iter()
            .find(|j| matches!(j.annotation, JobAnnotation::Current))
    }

    /// Returns a mutable reference to the current job, if there is one.
    pub fn current_job_mut(&mut self) -> Option<&mut Job> {
        self.jobs
            .iter_mut()
            .find(|j| matches!(j.annotation, JobAnnotation::Current))
    }

    /// Returns the previous job, if there is one.
    pub fn prev_job(&self) -> Option<&Job> {
        self.jobs
            .iter()
            .find(|j| matches!(j.annotation, JobAnnotation::Previous))
    }

    /// Returns a mutable reference to the previous job, if there is one.
    pub fn prev_job_mut(&mut self) -> Option<&mut Job> {
        self.jobs
            .iter_mut()
            .find(|j| matches!(j.annotation, JobAnnotation::Previous))
    }

    /// Tries to resolve the given job specification to a job.
    ///
    /// # Arguments
    ///
    /// * `job_spec` - The job specification to resolve.
    pub fn resolve_job_spec(&mut self, job_spec: &str) -> Option<&mut Job> {
        let index = self.resolve_job_spec_index(job_spec.strip_prefix('%')?)?;
        self.jobs.get_mut(index)
    }

    fn resolve_job_spec_index(&self, spec: &str) -> Option<usize> {
        match spec {
            "" | "%" | "+" => self.jobs.iter().position(Job::is_current),
            "-" => self.jobs.iter().position(Job::is_prev),
            s if s.bytes().all(|byte| byte.is_ascii_digit()) => {
                let id = s.parse::<usize>().ok()?;
                self.jobs.iter().position(|job| job.id == id)
            }
            s => {
                let mut matches = self.jobs.iter().enumerate().filter(|(_, job)| {
                    if let Some(needle) = s.strip_prefix('?') {
                        job.command_line.contains(needle)
                    } else {
                        job.command_line.starts_with(s)
                    }
                });
                let (index, _) = matches.next()?;
                matches.next().is_none().then_some(index)
            }
        }
    }

    /// Removes the specified job from shell management without stopping it. With
    /// `mark_only`, keeps it managed but excludes it from hangup on shell exit.
    /// A missing operand selects the current job. Returns whether a job matched.
    pub fn disown_job(&mut self, operand: Option<&str>, mark_only: bool) -> bool {
        let index = match operand {
            None => self.resolve_job_spec_index("+"),
            Some("") => None,
            Some(spec) => {
                if let Ok(pid) = spec.parse::<sys::process::ProcessId>() {
                    self.jobs.iter().position(|job| job.has_process_id(pid))
                } else {
                    self.resolve_job_spec_index(spec.strip_prefix('%').unwrap_or(spec))
                }
            }
        };
        let Some(index) = index else {
            return false;
        };
        if mark_only {
            self.jobs[index].no_hangup = true;
        } else {
            self.jobs.remove(index);
            self.refresh_annotations();
        }
        true
    }

    /// Removes or marks all jobs, restricting the selection to running jobs if requested.
    pub fn disown_jobs(&mut self, running_only: bool, mark_only: bool) {
        let matches = |job: &Job| !running_only || matches!(job.state, JobState::Running);
        if mark_only {
            for job in self.jobs.iter_mut().filter(|job| matches(job)) {
                job.no_hangup = true;
            }
        } else {
            self.jobs.retain(|job| !matches(job));
            self.refresh_annotations();
        }
    }

    fn refresh_annotations(&mut self) {
        let jobs = self.jobs.iter().enumerate().rev();
        let mut preferred = jobs
            .clone()
            .filter(|(_, job)| matches!(job.state, JobState::Stopped))
            .chain(
                jobs.filter(|(_, job)| matches!(job.state, JobState::Running | JobState::Unknown)),
            )
            .map(|(index, _)| index);
        let current = preferred.next();
        let previous = preferred.next();
        for (index, job) in self.jobs.iter_mut().enumerate() {
            job.annotation = match Some(index) {
                index if index == current => JobAnnotation::Current,
                index if index == previous => JobAnnotation::Previous,
                _ => JobAnnotation::None,
            };
        }
    }

    #[cfg(unix)] // ast-grep-ignore: platform-cfg-outside-sys
    pub(crate) fn hangup(&mut self) {
        let signal = traps::TrapSignal::Signal(sys::signal::Signal::SIGHUP);
        for job in &mut self.jobs {
            if !job.no_hangup && job.poll_done().is_ok() && !matches!(job.state, JobState::Done) {
                let _ = job.kill(signal);
            }
        }
    }

    pub(crate) fn has_process_substitutions(&self) -> bool {
        !self.process_substitutions.is_empty()
    }

    pub(crate) fn add_process_substitution(
        &mut self,
        file: &OpenFile,
        task: tasks::TaskHandle<()>,
    ) {
        let endpoint: Weak<dyn Send + Sync> = match file {
            OpenFile::PipeReader(reader) => Arc::<std::io::PipeReader>::downgrade(reader),
            OpenFile::PipeWriter(writer) => Arc::<std::io::PipeWriter>::downgrade(writer),
            _ => return,
        };
        self.reap_process_substitutions();
        self.process_substitutions
            .push(ProcessSubstitution { endpoint, task });
    }

    pub(crate) fn inherit_process_substitutions(&mut self, stage: &mut Self) {
        self.process_substitutions
            .append(&mut stage.process_substitutions);
    }

    fn reap_process_substitutions(&mut self) {
        self.process_substitutions
            .retain_mut(|substitution| (&mut substitution.task).now_or_never().is_none());
    }

    /// Waits for all managed jobs to complete.
    pub async fn wait_all(&mut self) -> Result<Vec<Job>, error::Error> {
        for job in &mut self.jobs {
            // The caller wants the jobs, not their statuses: `wait` with no operands returns 0
            // whatever they were.
            let _ = job.wait().await?;
        }

        // A later substitution can inherit an earlier one's endpoint. Wait
        // newest first, and don't wait while the shell still holds an endpoint
        // (e.g. `wait > >(cat)` or a descriptor preserved by `exec`).
        self.reap_process_substitutions();
        for index in (0..self.process_substitutions.len()).rev() {
            if self.process_substitutions[index].endpoint.strong_count() == 0 {
                (&mut self.process_substitutions[index].task).await?;
                self.process_substitutions.remove(index);
            }
        }

        Ok(self.sweep_completed_jobs())
    }

    /// Waits on a resolved job, leaving it managed if it stops rather than exits.
    pub async fn wait_job(
        &mut self,
        id: usize,
    ) -> Result<Option<(JobReference, ExecutionResult)>, error::Error> {
        let Some(index) = self.jobs.iter().position(|job| job.id == id) else {
            return Ok(None);
        };
        let job = &mut self.jobs[index];
        if matches!(job.state, JobState::Done) {
            return Ok(None);
        }
        let reference = job.wait_reference();
        let result = job.wait().await;
        self.remove_if_done(index);
        result.map(|result| Some((reference, result)))
    }

    /// Waits for one eligible job to exit. If `ids` is `None`, all managed,
    /// unwaited jobs are eligible; an empty selection returns `None`.
    pub async fn wait_next(
        &mut self,
        ids: Option<&HashSet<usize>>,
    ) -> Result<Option<(JobReference, ExecutionResult)>, error::Error> {
        let completed = {
            let mut candidates: FuturesUnordered<_> = self
                .jobs
                .iter_mut()
                .enumerate()
                .filter(|(_, job)| {
                    !matches!(job.state, JobState::Done)
                        && ids.is_none_or(|ids| ids.contains(&job.id))
                })
                .map(|(index, job)| async move {
                    let reference = job.wait_reference();
                    (index, reference, job.wait_for_exit().await)
                })
                .collect();
            // Dropping the other waits leaves their child futures and any remaining
            // pipeline stages in the job table.
            candidates.next().await
        };
        let Some((index, reference, result)) = completed else {
            return Ok(None);
        };
        self.remove_if_done(index);
        result.map(|result| Some((reference, result)))
    }

    fn remove_if_done(&mut self, index: usize) {
        if matches!(self.jobs[index].state, JobState::Done) {
            self.jobs.remove(index);
            self.refresh_annotations();
        }
    }

    /// Polls all managed jobs for completion.
    pub fn poll(&mut self) -> Result<Vec<JobResult>, error::Error> {
        self.reap_process_substitutions();
        let mut results = Vec::with_capacity(self.jobs.len());

        let mut i = 0;
        while i != self.jobs.len() {
            if let Some(result) = self.jobs[i].poll_done()? {
                let job = self.jobs.remove(i);
                results.push((job, result));
            } else if matches!(self.jobs[i].state, JobState::Done) {
                // TODO(jobs): This is a workaround to remove jobs that are done but for which we
                // don't know what happened.
                results.push((self.jobs.remove(i), Ok(ExecutionResult::success())));
            } else {
                i += 1;
            }
        }
        if !results.is_empty() {
            self.refresh_annotations();
        }

        Ok(results)
    }

    fn sweep_completed_jobs(&mut self) -> Vec<Job> {
        let mut completed_jobs = vec![];

        let mut i = 0;
        while i != self.jobs.len() {
            if self.jobs[i].tasks.is_empty() {
                completed_jobs.push(self.jobs.remove(i));
            } else {
                i += 1;
            }
        }

        if !completed_jobs.is_empty() {
            self.refresh_annotations();
        }
        completed_jobs
    }
}

/// Represents the current execution state of a job.
#[derive(Clone)]
pub enum JobState {
    /// Unknown state.
    Unknown,
    /// The job is running.
    Running,
    /// The job is stopped.
    Stopped,
    /// The job has completed.
    Done,
}

impl Display for JobState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown => write!(f, "Unknown"),
            Self::Running => write!(f, "Running"),
            Self::Stopped => write!(f, "Stopped"),
            Self::Done => write!(f, "Done"),
        }
    }
}

/// Represents an annotation for a job.
#[derive(Clone)]
pub enum JobAnnotation {
    /// No annotation.
    None,
    /// The job is the current job.
    Current,
    /// The job is the previous job.
    Previous,
}

impl Display for JobAnnotation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => write!(f, ""),
            Self::Current => write!(f, "+"),
            Self::Previous => write!(f, "-"),
        }
    }
}

/// An identifier accepted by `wait`, with a PID only when the job has a real child.
pub struct JobReference {
    id: usize,
    pid: Option<sys::process::ProcessId>,
}

impl Display for JobReference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.pid {
            Some(pid) => write!(f, "{pid}"),
            None => write!(f, "%{}", self.id),
        }
    }
}

/// Encapsulates a set of processes managed by the shell as a single unit.
pub struct Job {
    /// The tasks that make up the job.
    tasks: VecDeque<JobTask>,

    /// PID exposed to shell consumers for jobs managed by an internal task.
    representative_pid: Option<sys::process::ProcessId>,

    /// The annotation of the job (e.g., current, previous).
    annotation: JobAnnotation,

    no_hangup: bool,

    /// The shell-internal ID of the job.
    pub id: usize,

    /// The command line of the job.
    pub command_line: String,

    /// The current operational state of the job.
    pub state: JobState,
}

impl Display for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[{}]{:3}{}\t{}",
            self.id, self.annotation, self.state, self.command_line
        )
    }
}

impl Job {
    /// Returns a new job object.
    ///
    /// # Arguments
    ///
    /// * `children` - The job's known child processes.
    /// * `command_line` - The command line of the job.
    /// * `state` - The current operational state of the job.
    pub(crate) fn new<I>(tasks: I, command_line: String, state: JobState) -> Self
    where
        I: IntoIterator<Item = JobTask>,
    {
        Self {
            id: 0,
            tasks: tasks.into_iter().collect(),
            representative_pid: None,
            annotation: JobAnnotation::None,
            no_hangup: false,
            command_line,
            state,
        }
    }

    /// Returns a pid-style string for the job.
    pub fn to_pid_style_string(&self) -> String {
        let display_pid = self
            .representative_pid()
            .map_or(Cow::Borrowed("<pid unknown>"), |pid| {
                Cow::Owned(pid.to_string())
            });
        std::format!("[{}]{}\t{}", self.id, self.annotation, display_pid)
    }

    /// Returns the annotation of the job.
    pub fn annotation(&self) -> JobAnnotation {
        self.annotation.clone()
    }

    /// Returns the command name of the job.
    pub fn command_name(&self) -> &str {
        self.command_line
            .split_ascii_whitespace()
            .next()
            .unwrap_or_default()
    }

    /// Returns whether the job is the current job.
    pub const fn is_current(&self) -> bool {
        matches!(self.annotation, JobAnnotation::Current)
    }

    /// Returns whether the job is the previous job.
    pub const fn is_prev(&self) -> bool {
        matches!(self.annotation, JobAnnotation::Previous)
    }

    /// Polls whether the job has completed.
    pub fn poll_done(
        &mut self,
    ) -> Result<Option<Result<ExecutionResult, error::Error>>, error::Error> {
        let mut result: Option<Result<ExecutionResult, error::Error>> = None;

        tracing::debug!(target: trace_categories::JOBS, "Polling job {} for completion...", self.id);

        while !self.tasks.is_empty() {
            let task = &mut self.tasks[0];
            match task.poll() {
                Some(r) => {
                    self.tasks.remove(0);
                    result = Some(r);
                }
                None => {
                    return Ok(None);
                }
            }
        }

        tracing::debug!(target: trace_categories::JOBS, "Job {} has completed.", self.id);

        self.state = JobState::Done;

        Ok(result)
    }

    /// Waits for the job to complete or stop.
    pub async fn wait(&mut self) -> Result<ExecutionResult, error::Error> {
        let mut result = ExecutionResult::success();

        while let Some(task) = self.tasks.back_mut() {
            match task.wait().await? {
                JobTaskWaitResult::Completed(execution_result) => {
                    result = execution_result;
                    self.tasks.pop_back();
                }
                JobTaskWaitResult::Stopped => {
                    self.state = JobState::Stopped;
                    return Ok(ExecutionResult::stopped());
                }
            }
        }

        self.state = JobState::Done;
        Ok(result)
    }

    async fn wait_for_exit(&mut self) -> Result<ExecutionResult, error::Error> {
        let mut result = ExecutionResult::success();
        while let Some(task) = self.tasks.front_mut() {
            let outcome = task.wait_for_exit().await;
            self.tasks.pop_front();
            if self.tasks.is_empty() {
                self.state = JobState::Done;
            }
            result = outcome?;
        }
        Ok(result)
    }

    fn wait_reference(&self) -> JobReference {
        JobReference {
            id: self.id,
            pid: self.representative_pid(),
        }
    }

    /// Moves the job to execute in the background.
    pub fn move_to_background(&mut self) -> Result<(), error::Error> {
        self.continue_job()
    }

    /// Moves the job to execute in the foreground.
    pub fn move_to_foreground(&mut self) -> Result<(), error::Error> {
        // The job gets the terminal before it's continued, so that it doesn't find itself in the
        // background and stop again on reading from the terminal. (Without a terminal, as in a
        // script that enables job control, there's none to give it, and it's continued anyway.)
        if let Some(pgid) = self.own_process_group()
            && let Err(err) = sys::terminal::move_to_foreground(pgid)
        {
            tracing::debug!(target: trace_categories::JOBS, "not giving job {} the terminal: {err}", self.id);
        }

        self.continue_job()
    }

    /// Continues the job, and records it running.
    fn continue_job(&mut self) -> Result<(), error::Error> {
        if matches!(self.state, JobState::Stopped) {
            self.continue_processes()?;
            self.state = JobState::Running;
        } else {
            // As bash does for `fg`, continue it anyway: it may have been stopped without the
            // shell noticing yet (e.g., by reading from the terminal in the background).
            let _ = self.continue_processes();
        }

        Ok(())
    }

    /// Continues the job's stopped processes: all of its process group, if it has one.
    fn continue_processes(&self) -> Result<(), error::Error> {
        if let Some(pgid) = self.own_process_group() {
            sys::signal::continue_process_group(pgid)
        } else if let Some(pid) = self.representative_pid() {
            sys::signal::continue_process(pid)
        } else {
            Err(error::ErrorKind::FailedToSendSignal.into())
        }
    }

    /// Checks whether the job can be signaled.
    pub fn check_signalable(&self) -> Result<(), error::Error> {
        if let Some(pgid) = self.own_process_group() {
            sys::signal::check_process_group_signalable(pgid)
        } else if let Some(pid) = self.representative_pid() {
            sys::signal::check_signalable(pid)
        } else {
            Err(error::ErrorKind::FailedToSendSignal.into())
        }
    }

    /// Kills the job: sends the signal to all of its process group, if it has one. A job sent
    /// SIGTERM or SIGHUP is also continued, so that it acts on it if it's stopped.
    ///
    /// # Arguments
    ///
    /// * `signal` - The signal to send to the job.
    pub fn kill(&mut self, signal: traps::TrapSignal) -> Result<(), error::Error> {
        if let Some(pgid) = self.own_process_group() {
            sys::signal::kill_process_group(pgid, signal)?;
        } else if let Some(pid) = self.representative_pid() {
            sys::signal::kill_process(pid, signal)?;
        } else {
            return Err(error::ErrorKind::FailedToSendSignal.into());
        }

        // As bash does, continue a stopped job sent SIGTERM or SIGHUP, so that it acts on it;
        // and one not known to be stopped, which may have stopped without the shell's noticing.
        if sys::signal::continue_stopped_on(signal) {
            self.continue_job()?;
        }

        Ok(())
    }

    fn has_process_id(&self, pid: sys::process::ProcessId) -> bool {
        self.representative_pid == Some(pid)
            || self
                .tasks
                .iter()
                .any(|task| matches!(task, JobTask::External(child) if child.pid() == Some(pid)))
    }

    /// Tries to retrieve a "representative" pid for the job.
    pub fn representative_pid(&self) -> Option<sys::process::ProcessId> {
        if let Some(pid) = self.representative_pid {
            return Some(pid);
        }

        for task in &self.tasks {
            match task {
                JobTask::External(p) => {
                    if let Some(pid) = p.pid() {
                        return Some(pid);
                    }
                }
                JobTask::Internal(_) => (),
            }
        }
        None
    }

    /// Tries to retrieve the process group ID (PGID) of the job: that of its own process group,
    /// if it has one, or else its representative pid.
    pub fn process_group_id(&self) -> Option<sys::process::ProcessId> {
        self.own_process_group()
            .or_else(|| self.representative_pid())
    }

    /// Returns the job's own process group, if it has one: under job control, its processes
    /// run in a group of their own, which needn't be led by the first of them.
    fn own_process_group(&self) -> Option<sys::process::ProcessId> {
        self.tasks.iter().find_map(|task| match task {
            JobTask::External(child) => child.pgid(),
            JobTask::Internal(_) => None,
        })
    }
}

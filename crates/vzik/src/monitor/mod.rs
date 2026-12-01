use std::collections::HashMap;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::cli::MonitorOptions;
use crate::protocol::{MONITOR_SCHEMA, MONITOR_SCHEMA_VERSION, linux_bytes};

mod contract;
mod files;
mod process;
mod sockets;

use contract::{Class, DropCounts, Queue, QueuedRecord, SourceContext, parse_class};

pub(super) const QUEUE_CAPACITY: usize = 1024;
pub(super) const MAX_PROCESS_STATE: usize = 32_768;
pub(super) const MAX_SOCKET_STATE: usize = 65_536;
pub(super) const MAX_FILE_STATE: usize = 65_536;
pub(super) const MAX_WATCHES: usize = 65_536;
pub(super) const MAX_PAYLOAD: usize = 128 << 10;
pub(super) const PROCESS_SCAN_INTERVAL: Duration = Duration::from_millis(250);
pub(super) const SOCKET_SCAN_INTERVAL: Duration = Duration::from_millis(500);
pub(super) const MAX_FULL_FIELD: usize = 64 << 10;

struct Stats {
    provider: String,
    detection: String,
    events: u64,
    gaps: u64,
    dropped: u64,
    evictions: u64,
}

impl Stats {
    fn new(provider: &str, detection: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            detection: detection.to_owned(),
            events: 0,
            gaps: 0,
            dropped: 0,
            evictions: 0,
        }
    }
}

struct Output<'a, W> {
    writer: &'a mut W,
    seq: u64,
    events: u64,
    stats: HashMap<Class, Stats>,
}

impl<'a, W: Write> Output<'a, W> {
    fn new(writer: &'a mut W) -> Self {
        Self {
            writer,
            seq: 0,
            events: 0,
            stats: HashMap::new(),
        }
    }

    fn write(&mut self, mut value: Value) -> io::Result<()> {
        value["schema"] = json!(MONITOR_SCHEMA);
        value["schema_version"] = json!(MONITOR_SCHEMA_VERSION);
        value["seq"] = json!(self.seq);
        let mut line = serde_json::to_vec(&value).map_err(io::Error::other)?;
        line.push(b'\n');
        self.writer.write_all(&line)?;
        self.seq = self.seq.saturating_add(1);
        Ok(())
    }

    fn event(&mut self, record: Value) -> io::Result<()> {
        let class = record["class"].as_str().and_then(|id| match id {
            "process" => Some(Class::Process),
            "files" => Some(Class::Files),
            "sockets" => Some(Class::Sockets),
            _ => None,
        });
        if let Some(class) = class {
            let stats = self
                .stats
                .entry(class)
                .or_insert_with(|| Stats::new("unknown", "unknown"));
            stats.events += 1;
        }
        self.events += 1;
        self.write(record)
    }

    fn queued(&mut self, record: QueuedRecord) -> io::Result<()> {
        let value = record.value;
        match value["type"].as_str() {
            Some("event") => self.event(value),
            Some("gap") => {
                let Some(class) = value["class"].as_str().and_then(parse_class) else {
                    return self.write(value);
                };
                let provider = value["provider"].as_str().unwrap_or(&record.provider);
                let reason = value["reason"].as_str().unwrap_or("unknown");
                let dropped = value["dropped"].as_u64().unwrap_or(0);
                self.gap(
                    class,
                    provider,
                    reason,
                    dropped,
                    value.get("source").cloned(),
                )
            }
            _ => self.write(value),
        }
    }

    fn gap(
        &mut self,
        class: Class,
        provider: &str,
        reason: &str,
        dropped: u64,
        source: Option<Value>,
    ) -> io::Result<()> {
        let stats = self
            .stats
            .entry(class)
            .or_insert_with(|| Stats::new(provider, "unknown"));
        stats.gaps += 1;
        stats.dropped = stats.dropped.saturating_add(dropped);
        let mut record = json!({
            "type":"gap",
            "class":class.id(),
            "provider":provider,
            "reason":reason,
            "dropped":dropped,
        });
        if let Some(source) = source {
            record["source"] = source;
        }
        self.write(record)
    }

    /// Writes a snapshot whose ID is the `seq` of its `snapshot_start` record.
    fn snapshot(
        &mut self,
        classes: &[Class],
        process: &[Value],
        sockets: &[Value],
        files: &[Value],
    ) -> io::Result<()> {
        let id = self.seq;
        self.write(json!({"type":"snapshot_start", "snapshot_id":id}))?;
        for class in [Class::Process, Class::Sockets, Class::Files] {
            if !classes.contains(&class) {
                continue;
            }
            let items = match class {
                Class::Process => process,
                Class::Sockets => sockets,
                Class::Files => files,
            };
            self.write(json!({
                "type":"snapshot_state",
                "class":class.id(),
                "snapshot_id":id,
                "items":items,
            }))?;
        }
        self.write(json!({"type":"snapshot_end", "snapshot_id":id}))
    }
}

struct Coordinator {
    receiver: mpsc::Receiver<QueuedRecord>,
    dropped: Arc<DropCounts>,
    stop: Arc<AtomicBool>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl Coordinator {
    fn new(full: bool) -> (Self, SourceContext) {
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        let dropped = Arc::new(DropCounts::default());
        let stop = Arc::new(AtomicBool::new(false));
        let queue = Arc::new(Queue::new(sender, Arc::clone(&dropped)));
        let context = SourceContext::new(queue, Arc::clone(&stop), full);
        (
            Self {
                receiver,
                dropped,
                stop,
                workers: Vec::new(),
            },
            context,
        )
    }

    fn spawn(
        &mut self,
        context: &SourceContext,
        worker: impl FnOnce(SourceContext) + Send + 'static,
    ) {
        let context = context.clone();
        self.workers.push(thread::spawn(move || worker(context)));
    }
}

pub fn run(
    options: MonitorOptions,
    writer: &mut impl Write,
    interruption: Option<&AtomicUsize>,
) -> i32 {
    let selected = options.classes.clone();
    let process_enabled = selected.contains(&Class::Process);
    let files_enabled = selected.contains(&Class::Files);
    let sockets_enabled = selected.contains(&Class::Sockets);

    let (mut coordinator, context) = Coordinator::new(options.full);
    let mut output = Output::new(writer);
    let mut stats = HashMap::new();

    let process = if process_enabled {
        process::prepare_process(&options, &context.queue)
    } else {
        None
    };
    let (fanotify, files, file_error) = if files_enabled {
        match files::FanotifySource::new(&options) {
            Ok(source) => (Some(source), None, None),
            Err(fanotify_error) => match files::FileSource::new(&options) {
                Ok(source) => (
                    None,
                    Some(source),
                    options
                        .verbose
                        .then_some(("fanotify".to_owned(), fanotify_error.to_string())),
                ),
                Err(error) => (None, None, Some(("inotify".to_owned(), error.to_string()))),
            },
        }
    } else {
        (None, None, None)
    };
    let sockets = if sockets_enabled {
        sockets::read_socket_states().unwrap_or_default()
    } else {
        std::collections::BTreeMap::new()
    };
    let socket_provider = "procfs";

    let process_provider = process
        .as_ref()
        .map_or("procfs_scan", |source| source.provider);
    let process_detection = process
        .as_ref()
        .map_or("sampled", |source| source.detection);
    if process_enabled {
        stats.insert(
            Class::Process,
            Stats::new(process_provider, process_detection),
        );
    }

    let file_provider = if fanotify.is_some() {
        "fanotify"
    } else if files.is_some() {
        "inotify"
    } else {
        "unavailable"
    };
    let file_detection = if fanotify.is_some() || files.is_some() {
        "exact"
    } else {
        "unavailable"
    };
    if files_enabled {
        stats.insert(Class::Files, Stats::new(file_provider, file_detection));
    }
    if sockets_enabled {
        stats.insert(Class::Sockets, Stats::new(socket_provider, "sampled"));
    }
    output.stats = stats;

    let classes = selected
        .iter()
        .map(|class| {
            let value = match *class {
                Class::Process => {
                    json!({"provider":process_provider,"detection":process_detection})
                }
                Class::Files => json!({"provider":file_provider,"detection":file_detection}),
                Class::Sockets => json!({"provider":socket_provider,"detection":"sampled"}),
            };
            (class.id().to_owned(), value)
        })
        .collect::<Map<_, _>>();
    let _ = output.write(json!({
        "type":"stream_start",
        "collector":{
            "name":"vzik",
            "version":env!("CARGO_PKG_VERSION"),
            "build_id":concat!(env!("CARGO_PKG_NAME"), "-", env!("CARGO_PKG_VERSION")),
            "target":format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        },
        "classes":classes,
        "filters":options.filters.iter().map(|path| linux_bytes(path.as_os_str().as_bytes())).collect::<Vec<_>>(),
        "glob":options.path_glob,
        "limits":{"queue":QUEUE_CAPACITY,"max_processes":MAX_PROCESS_STATE,"max_sockets":MAX_SOCKET_STATE,"max_files":MAX_FILE_STATE,"max_watches":MAX_WATCHES,"max_payload_bytes":MAX_PAYLOAD},
        "full":options.full,
        "sensitive":process_enabled || options.full,
        "verbose":options.verbose,
    }));

    if let Some((provider, message)) = file_error {
        let _ = output.write(json!({
            "type":"diagnostic",
            "class":"files",
            "diagnostic":{
                "provider":provider,
                "code":"provider_unavailable",
                "message":message,
            },
        }));
    }

    for gap in files
        .as_ref()
        .into_iter()
        .flat_map(|source| source.setup_gaps.iter())
    {
        let path = linux_bytes(gap.path.as_os_str().as_bytes());
        let _ = output.gap(Class::Files, "inotify", gap.reason, 0, Some(path.clone()));
        if let Some(error) = &gap.error {
            let _ = output.write(json!({
                "type":"diagnostic",
                "class":"files",
                "diagnostic":{
                    "provider":"inotify",
                    "code":gap.reason,
                    "source":path,
                    "message":error,
                },
            }));
        }
    }

    let process_items = process
        .as_ref()
        .map(|source| {
            source
                .initial
                .values()
                .map(|state| state.value.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let socket_items = sockets
        .values()
        .map(|state| state.value.clone())
        .collect::<Vec<_>>();
    let file_items = if files_enabled {
        files::file_snapshot(&options.filters, options.path_glob.as_deref())
    } else {
        Vec::new()
    };
    let _ = output.snapshot(&selected, &process_items, &socket_items, &file_items);

    if let Some(process) = process {
        coordinator.spawn(&context, move |context| {
            process::process_worker(context, process)
        });
    }
    if let Some(fanotify) = fanotify {
        coordinator.spawn(&context, move |context| {
            files::fanotify_worker(context, fanotify)
        });
    } else if let Some(files) = files {
        coordinator.spawn(&context, move |context| files::file_worker(context, files));
    }
    if sockets_enabled {
        coordinator.spawn(&context, move |context| {
            sockets::socket_worker(context, sockets)
        });
    }
    collect(coordinator, context, &options, output, interruption)
}

fn collect(
    coordinator: Coordinator,
    context: SourceContext,
    options: &MonitorOptions,
    mut output: Output<'_, impl Write>,
    interruption: Option<&AtomicUsize>,
) -> i32 {
    // Only workers keep the queue connected during collection.
    drop(context);
    let Coordinator {
        receiver,
        dropped,
        stop,
        workers,
    } = coordinator;
    let selected = &options.classes;

    let start = Instant::now();
    let snapshot_interval = options.snapshot_interval;
    let mut next_snapshot = snapshot_interval.map(|interval| start + interval);
    let stop_reason = loop {
        if interruption.is_some_and(|value| value.load(Ordering::Relaxed) != 0) {
            break "signal";
        }
        if options
            .duration
            .is_some_and(|duration| start.elapsed() >= duration)
        {
            break "duration";
        }
        if options
            .max_events
            .is_some_and(|limit| output.events >= limit)
        {
            break "max_events";
        }
        if let Some(deadline) = next_snapshot
            && Instant::now() >= deadline
        {
            let process_items = if selected.contains(&Class::Process) {
                process::scan_processes(options.full)
                    .into_values()
                    .map(|state| state.value)
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            let socket_items = if selected.contains(&Class::Sockets) {
                sockets::read_socket_states()
                    .unwrap_or_default()
                    .into_values()
                    .map(|state| state.value)
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            let file_items = if selected.contains(&Class::Files) {
                files::file_snapshot(&options.filters, options.path_glob.as_deref())
            } else {
                Vec::new()
            };
            if output
                .snapshot(selected, &process_items, &socket_items, &file_items)
                .is_err()
            {
                stop.store(true, Ordering::Relaxed);
                return 141;
            }
            next_snapshot = snapshot_interval.map(|interval| Instant::now() + interval);
        }

        if let Err(error) = drain_drops(&dropped, &mut output) {
            stop.store(true, Ordering::Relaxed);
            return if error.kind() == io::ErrorKind::BrokenPipe {
                141
            } else {
                5
            };
        }

        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(record) => {
                if let Err(error) = output.queued(record) {
                    stop.store(true, Ordering::Relaxed);
                    return if error.kind() == io::ErrorKind::BrokenPipe {
                        141
                    } else {
                        5
                    };
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break "provider_stopped",
        }
    };

    stop.store(true, Ordering::Relaxed);
    for worker in workers {
        let _ = worker.join();
    }
    if let Err(error) = drain_drops(&dropped, &mut output) {
        return if error.kind() == io::ErrorKind::BrokenPipe {
            141
        } else {
            5
        };
    }
    while let Ok(record) = receiver.try_recv() {
        if let Err(error) = output.queued(record) {
            return if error.kind() == io::ErrorKind::BrokenPipe {
                141
            } else {
                5
            };
        }
        if options
            .max_events
            .is_some_and(|limit| output.events >= limit)
        {
            break;
        }
    }

    let collection_outcome = if output.stats.values().any(|stats| {
        stats.detection != "exact" || stats.gaps != 0 || stats.dropped != 0 || stats.evictions != 0
    }) {
        "degraded"
    } else {
        "complete"
    };
    let classes = selected
        .iter()
        .map(|class| {
            let stats = output.stats.get(class).expect("class stats");
            (
                class.id().to_owned(),
                json!({
                    "provider":stats.provider,
                    "detection":stats.detection,
                    "events":stats.events,
                    "gaps":stats.gaps,
                    "dropped":stats.dropped,
                    "evictions":stats.evictions,
                }),
            )
        })
        .collect::<Map<_, _>>();
    if output
        .write(json!({
            "type":"stream_end",
            "stop_reason":stop_reason,
            "collection_outcome":collection_outcome,
            "classes":classes,
        }))
        .is_err()
    {
        return 141;
    }
    if output.writer.flush().is_err() {
        return 5;
    }
    if collection_outcome == "complete" {
        0
    } else {
        3
    }
}

fn drain_drops<W: Write>(dropped: &DropCounts, output: &mut Output<'_, W>) -> io::Result<()> {
    for ((class, provider), count) in dropped.take() {
        output.gap(class, &provider, "output_queue", count, None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor_options(classes: Vec<Class>) -> MonitorOptions {
        MonitorOptions {
            filters: Vec::new(),
            path_glob: None,
            classes,
            duration: Some(Duration::from_secs(2)),
            snapshot_interval: None,
            max_events: None,
            full: false,
            verbose: false,
        }
    }

    #[test]
    fn collection_ends_after_zero_or_one_producers_and_flushes_provider_failure() {
        let options = monitor_options(vec![Class::Files]);
        for failed in [false, true] {
            let (coordinator, context) = Coordinator::new(false);
            if failed {
                let source = context.clone();
                source.provider_stopped(Class::Files, "inotify", "provider failed");
            }

            let mut bytes = Vec::new();
            let mut output = Output::new(&mut bytes);
            let stats = if failed {
                Stats::new("inotify", "exact")
            } else {
                Stats::new("unavailable", "unavailable")
            };
            output.stats.insert(Class::Files, stats);
            assert_eq!(collect(coordinator, context, &options, output, None), 3);

            let records = serde_json::Deserializer::from_slice(&bytes)
                .into_iter::<Value>()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            let end = records.last().unwrap();
            assert_eq!(end["type"], "stream_end");
            assert_eq!(end["stop_reason"], "provider_stopped");
            assert_eq!(end["classes"]["files"]["gaps"], u64::from(failed));
            if failed {
                assert_eq!(records.len(), 3);
                assert_eq!(records[0]["type"], "gap");
                assert_eq!(records[0]["reason"], "provider_stopped");
                assert_eq!(records[1]["type"], "diagnostic");
                assert_eq!(records[1]["diagnostic"]["message"], "provider failed");
            } else {
                assert_eq!(records.len(), 1);
            }
        }
    }

    #[test]
    fn collection_keeps_other_producers_active_after_a_failure() {
        struct Records {
            values: Vec<Value>,
            active: SourceContext,
        }

        impl Write for Records {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                let record: Value = serde_json::from_slice(bytes).unwrap();
                if record["type"] == "gap" && record["class"] == "files" {
                    self.active.event(
                        Class::Sockets,
                        "procfs",
                        "socket_observed",
                        json!({"inode":42}),
                        "sampled",
                    );
                }
                self.values.push(record);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let mut options = monitor_options(vec![Class::Files, Class::Sockets]);
        options.max_events = Some(1);
        let (coordinator, context) = Coordinator::new(false);
        {
            let source = context.clone();
            source.provider_stopped(Class::Files, "inotify", "provider failed");
        }
        let mut records = Records {
            values: Vec::new(),
            active: context.clone(),
        };
        let mut output = Output::new(&mut records);
        output
            .stats
            .insert(Class::Files, Stats::new("inotify", "exact"));
        output
            .stats
            .insert(Class::Sockets, Stats::new("procfs", "sampled"));
        assert_eq!(collect(coordinator, context, &options, output, None), 3);

        assert_eq!(records.values.len(), 4);
        assert_eq!(records.values[0]["reason"], "provider_stopped");
        assert_eq!(records.values[2]["event"], "socket_observed");
        let end = &records.values[3];
        assert_eq!(end["stop_reason"], "max_events");
        assert_eq!(end["classes"]["sockets"]["events"], 1);
    }

    #[test]
    fn active_producer_does_not_prevent_duration_limit() {
        let mut options = monitor_options(vec![Class::Sockets]);
        options.duration = Some(Duration::from_millis(1));
        let (coordinator, context) = Coordinator::new(false);
        let active = context.clone();
        let mut bytes = Vec::new();
        let mut output = Output::new(&mut bytes);
        output
            .stats
            .insert(Class::Sockets, Stats::new("procfs", "sampled"));
        assert_eq!(collect(coordinator, context, &options, output, None), 3);
        drop(active);

        let end: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(end["type"], "stream_end");
        assert_eq!(end["stop_reason"], "duration");
    }

    #[test]
    fn connector_parser_keeps_only_process_events() {
        let mut message = vec![0_u8; 16 + 20 + 32];
        let message_length = message.len() as u16;
        message[0..2].copy_from_slice(&message_length.to_ne_bytes());
        let data = 36;
        message[data..data + 4].copy_from_slice(&2_u32.to_ne_bytes());
        message[data + 16..data + 20].copy_from_slice(&42_u32.to_ne_bytes());
        message[data + 20..data + 24].copy_from_slice(&42_u32.to_ne_bytes());
        let events = process::parse_connector_events(&message);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, "process_exec");
        assert_eq!(events[0].1, 42);
    }

    #[test]
    fn duration_parser_is_bounded_and_unitful() {
        assert_eq!(
            crate::cli::parse_duration("250ms").unwrap(),
            Duration::from_millis(250)
        );
        assert!(crate::cli::parse_duration("0s").is_err());
        assert!(crate::cli::parse_duration("10").is_err());
    }
}

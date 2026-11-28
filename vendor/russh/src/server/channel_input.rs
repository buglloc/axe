use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use tokio::io::{AsyncRead, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::sync::{Semaphore, mpsc::UnboundedSender};

use super::Msg;
use crate::{Channel, ChannelId, ChannelWriteHalf};

#[derive(Debug)]
pub(crate) struct InputSink {
    stream: Option<DuplexStream>,
    closed: Arc<Semaphore>,
}

pub(crate) struct InputPipe {
    stream: DuplexStream,
    closed: Arc<Semaphore>,
    grant: UnboundedSender<Msg>,
    batch: u32,
}

impl InputSink {
    pub(crate) fn new(window: u32, grant: UnboundedSender<Msg>) -> (Self, InputPipe) {
        let (tx, rx) = tokio::io::duplex(window as usize);
        let closed = Arc::new(Semaphore::new(0));
        (
            Self {
                stream: Some(tx),
                closed: closed.clone(),
            },
            InputPipe {
                stream: rx,
                closed,
                grant,
                batch: (window / 2).max(1),
            },
        )
    }

    pub(crate) fn eof(&mut self) {
        self.stream.take();
    }

    pub(crate) async fn write(&mut self, data: &[u8]) {
        if let Some(stream) = &mut self.stream {
            // The receive window tracks free space in this pipe. The dispatcher
            // has already reserved every byte in this write against that window.
            let _ = stream.write_all(data).await;
        }
    }
}

impl Drop for InputSink {
    fn drop(&mut self) {
        self.closed.close();
    }
}

/// Normal input data for a server channel with consumption-based receive credit.
/// A peer EOF drains buffered data; a full channel close also wakes `closed()`.
pub struct ChannelInput {
    pipe: InputPipe,
    channel: ChannelId,
    used: u32,
}

impl ChannelInput {
    /// Wait for a full channel close or the end of the SSH connection, separately
    /// from EOF. The future can be polled while a read or write is backpressured.
    pub fn closed(&self) -> impl Future<Output = ()> + use<> {
        let closed = self.pipe.closed.clone();
        async move {
            let _ = closed.acquire().await;
        }
    }
}

impl AsyncRead for ChannelInput {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        output: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = output.filled().len();
        ready!(Pin::new(&mut self.pipe.stream).poll_read(cx, output))?;
        self.used += (output.filled().len() - before) as u32;
        if self.used >= self.pipe.batch {
            let bytes = std::mem::take(&mut self.used);
            let _ = self.pipe.grant.send(Msg::ChannelInputConsumed {
                channel: self.channel,
                bytes,
            });
        }
        Poll::Ready(Ok(()))
    }
}

impl Channel<Msg> {
    /// Split a server channel configured with `Config::channel_input_flow_control`.
    /// Normal input is read from `ChannelInput` instead of `Channel::wait`.
    pub fn into_windowed_parts(self) -> Option<(ChannelInput, ChannelWriteHalf<Msg>)> {
        let (reader, writer) = self.split();
        let input = ChannelInput {
            pipe: reader.input?,
            channel: writer.id(),
            used: 0,
        };
        Some((input, writer))
    }
}

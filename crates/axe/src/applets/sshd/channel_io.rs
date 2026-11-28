use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use bytes::{Buf, Bytes};
use russh::{ChannelMsg, ChannelReadHalf};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::mpsc;

pub(super) const MAX_PACKET_SIZE: u32 = 32 * 1024;
const QUEUE_PACKETS: usize = 128;

pub(super) enum InputEnd {
    Closed,
    Overflow,
}

pub(super) struct ChannelInput {
    packets: mpsc::Receiver<Bytes>,
    current: Bytes,
}

impl ChannelInput {
    pub(super) fn new(reader: ChannelReadHalf) -> (Self, impl Future<Output = InputEnd>) {
        let (sender, packets) = mpsc::channel(QUEUE_PACKETS);
        (
            Self {
                packets,
                current: Bytes::new(),
            },
            receive(reader, sender),
        )
    }

    pub(super) async fn copy_to(mut self, mut destination: impl AsyncWrite + Unpin) {
        while let Some(data) = self.packets.recv().await {
            if destination.write_all(&data).await.is_err() {
                return;
            }
        }
    }
}

impl AsyncRead for ChannelInput {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        output: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.current.is_empty() {
            let Some(packet) = ready!(self.packets.poll_recv(cx)) else {
                return Poll::Ready(Ok(()));
            };
            self.current = packet;
        }
        let read = output.remaining().min(self.current.len());
        output.put_slice(&self.current[..read]);
        self.current.advance(read);
        Poll::Ready(Ok(()))
    }
}

async fn receive(mut reader: ChannelReadHalf, sender: mpsc::Sender<Bytes>) -> InputEnd {
    let mut sender = Some(sender);
    while let Some(message) = reader.wait().await {
        match message {
            ChannelMsg::Data { data } if !data.is_empty() => {
                if let Some(queue) = &sender {
                    // russh grants receive credit before application consumption. Close only
                    // this channel on overflow rather than stalling the connection dispatcher.
                    if data.len() > MAX_PACKET_SIZE as usize {
                        return InputEnd::Overflow;
                    }
                    match queue.try_send(data) {
                        Ok(()) => {}
                        Err(mpsc::error::TrySendError::Closed(_)) => {
                            sender.take();
                        }
                        Err(mpsc::error::TrySendError::Full(_)) => return InputEnd::Overflow,
                    }
                }
            }
            ChannelMsg::Eof => {
                sender.take();
            }
            ChannelMsg::Close => break,
            _ => {}
        }
    }
    InputEnd::Closed
}

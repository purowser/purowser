//! Stream helpers: a body that records what passes through it, a stream with bytes put back in front, and a
//! WebSocket frame counter.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use bytes::{Buf, Bytes, BytesMut};
use hyper::body::{Body, Frame, SizeHint};
use pw_protocol::net::ExchangeState;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::server::Shared;
use crate::upstream::BoxError;

/// Passes a body through, keeping its first `limit` bytes (when `keep`) and its size; tells the store when it ends.
pub(crate) struct Tee<B> {
    inner: B,
    shared: Arc<Shared>,
    id: u64,
    request: bool,
    keep: bool,
    limit: usize,
    buf: BytesMut,
    size: u64,
    truncated: bool,
    done: bool,
}

impl<B> Tee<B> {
    pub fn new(
        inner: B,
        shared: Arc<Shared>,
        id: u64,
        request: bool,
        keep: bool,
        limit: usize,
    ) -> Self {
        Self {
            inner,
            shared,
            id,
            request,
            keep,
            limit,
            buf: BytesMut::new(),
            size: 0,
            truncated: false,
            done: false,
        }
    }

    fn finish(&mut self, error: Option<String>) {
        if self.done {
            return;
        }
        self.done = true;
        let bytes = std::mem::take(&mut self.buf).freeze();
        if self.request {
            self.shared
                .store
                .set_body(self.id, true, bytes, self.size, self.truncated);
            return;
        }
        if self.keep {
            self.shared
                .store
                .set_body(self.id, false, bytes, self.size, self.truncated);
        }
        let size = self.size;
        self.shared.store.update(self.id, |r| {
            r.response_size = size;
            r.duration_ms = Some(r.started.elapsed().as_millis() as u64);
            match error {
                None => r.state = ExchangeState::Done,
                Some(e) => {
                    r.state = ExchangeState::Failed;
                    r.error = Some(e);
                }
            }
        });
        self.shared.emit("net.response", self.id);
    }
}

impl<B> Body for Tee<B>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: Into<BoxError>,
{
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = &mut *self;
        match ready!(Pin::new(&mut this.inner).poll_frame(cx)) {
            Some(Ok(frame)) => {
                if let Some(d) = frame.data_ref() {
                    this.size += d.len() as u64;
                    if this.keep || this.request {
                        let room = this.limit.saturating_sub(this.buf.len());
                        this.buf.extend_from_slice(&d[..d.len().min(room)]);
                        this.truncated |= d.len() > room;
                    }
                }
                // hyper stops polling a body once it reports its end (e.g. `Content-Length` reached).
                if this.inner.is_end_stream() {
                    this.finish(None);
                }
                Poll::Ready(Some(Ok(frame)))
            }
            Some(Err(e)) => {
                let e: BoxError = e.into();
                this.finish(Some(e.to_string()));
                Poll::Ready(Some(Err(e)))
            }
            None => {
                this.finish(None);
                Poll::Ready(None)
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

impl<B> Drop for Tee<B> {
    fn drop(&mut self) {
        // Never read to the end: there was nothing to read (a `HEAD`, a 204), or the page went away mid-body.
        let error = (!self.request && self.size > 0)
            .then(|| "the page stopped reading the response".to_string());
        self.finish(error);
    }
}

/// `inner`, with `pre` read first (bytes already taken off it to look at).
pub(crate) struct Rewind<T> {
    pre: Bytes,
    inner: T,
}

impl<T> Rewind<T> {
    pub fn new(pre: Bytes, inner: T) -> Self {
        Self { pre, inner }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for Rewind<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if !self.pre.is_empty() {
            let n = self.pre.len().min(buf.remaining());
            buf.put_slice(&self.pre[..n]);
            self.pre.advance(n);
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Rewind<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Counts WebSocket frames in one direction of a byte stream (RFC 6455 framing).
#[derive(Default)]
pub(crate) struct FrameCounter {
    header: Vec<u8>,
    /// Payload bytes of the current frame still to skip.
    remaining: u64,
    pub frames: u64,
    pub bytes: u64,
}

impl FrameCounter {
    pub fn feed(&mut self, mut data: &[u8]) {
        self.bytes += data.len() as u64;
        while !data.is_empty() {
            if self.remaining > 0 {
                let n = (self.remaining as usize).min(data.len());
                self.remaining -= n as u64;
                data = &data[n..];
                continue;
            }
            self.header.push(data[0]);
            data = &data[1..];
            if let Some(len) = self.header_done() {
                self.frames += 1;
                self.remaining = len;
                self.header.clear();
            }
        }
    }

    /// The payload length once the whole header is in.
    fn header_done(&self) -> Option<u64> {
        let h = &self.header;
        if h.len() < 2 {
            return None;
        }
        let mask = if h[1] & 0x80 != 0 { 4 } else { 0 };
        let (len, ext) = match h[1] & 0x7f {
            126 => (None, 2),
            127 => (None, 8),
            n => (Some(n as u64), 0),
        };
        if h.len() < 2 + ext + mask {
            return None;
        }
        Some(len.unwrap_or_else(|| h[2..2 + ext].iter().fold(0u64, |a, b| a << 8 | *b as u64)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_frames_split_anywhere() {
        // A masked 5-byte text frame, a 300-byte unmasked binary frame, a close frame.
        let mut stream = vec![0x81, 0x85, 1, 2, 3, 4, b'h', b'e', b'l', b'l', b'o'];
        stream.extend([0x82, 126, 0x01, 0x2c]);
        stream.extend(std::iter::repeat_n(0u8, 300));
        stream.extend([0x88, 0x00]);
        for split in [1, 3, 7, 64] {
            let mut c = FrameCounter::default();
            for chunk in stream.chunks(split) {
                c.feed(chunk);
            }
            assert_eq!(c.frames, 3, "split {split}");
            assert_eq!(c.bytes, stream.len() as u64);
        }
    }
}

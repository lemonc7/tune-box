use std::{
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    task::{Context, Poll},
};

use axum::serve::Listener;
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

pub(super) struct ShutdownListener {
    listener: TcpListener,
    shutdown: CancellationToken,
}

impl ShutdownListener {
    pub(super) fn new(listener: TcpListener, shutdown: CancellationToken) -> Self {
        Self { listener, shutdown }
    }
}

impl Listener for ShutdownListener {
    type Io = ShutdownIo<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let (stream, address) = <TcpListener as Listener>::accept(&mut self.listener).await;
        (ShutdownIo::new(stream, self.shutdown.clone()), address)
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.listener.local_addr()
    }
}

pub(super) struct ShutdownIo<T> {
    inner: T,
    // Reads and writes can be polled by different tasks after a WebSocket upgrade.
    // Each direction needs its own cancellation waker.
    read_closed: Pin<Box<WaitForCancellationFutureOwned>>,
    write_closed: Pin<Box<WaitForCancellationFutureOwned>>,
}

impl<T> ShutdownIo<T> {
    fn new(inner: T, shutdown: CancellationToken) -> Self {
        Self {
            inner,
            read_closed: Box::pin(shutdown.clone().cancelled_owned()),
            write_closed: Box::pin(shutdown.cancelled_owned()),
        }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for ShutdownIo<T> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.read_closed.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut this.inner).poll_read(cx, buffer)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for ShutdownIo<T> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.write_closed.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()));
        }
        Pin::new(&mut this.inner).poll_write(cx, bytes)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffers: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.write_closed.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()));
        }
        Pin::new(&mut this.inner).poll_write_vectored(cx, buffers)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.write_closed.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};
    use tokio::time::{Duration, timeout};

    #[tokio::test]
    async fn cancels_a_read_waiting_for_request_bytes() {
        let shutdown = CancellationToken::new();
        let (stream, _peer) = duplex(1);
        let mut stream = ShutdownIo::new(stream, shutdown.clone());
        let read = tokio::spawn(async move { stream.read_u8().await });
        tokio::task::yield_now().await;
        shutdown.cancel();
        let error = timeout(Duration::from_millis(500), read)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[tokio::test]
    async fn cancels_a_write_waiting_for_a_slow_reader() {
        let shutdown = CancellationToken::new();
        let (stream, _peer) = duplex(1);
        let mut stream = ShutdownIo::new(stream, shutdown.clone());
        stream.write_all(b"x").await.unwrap();
        let write = tokio::spawn(async move { stream.write_all(b"more").await });
        tokio::task::yield_now().await;
        shutdown.cancel();
        let error = timeout(Duration::from_millis(500), write)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    }

    #[tokio::test]
    async fn transfers_data_normally_before_shutdown() {
        let (stream, mut peer) = duplex(16);
        let mut stream = ShutdownIo::new(stream, CancellationToken::new());
        peer.write_all(b"request").await.unwrap();
        let mut buffer = [0; 7];
        stream.read_exact(&mut buffer).await.unwrap();
        assert_eq!(&buffer, b"request");
        stream.write_all(b"response").await.unwrap();
        let mut buffer = [0; 8];
        peer.read_exact(&mut buffer).await.unwrap();
        assert_eq!(&buffer, b"response");
    }
}

//! The per-download writer thread.
//!
//! Workers hand received chunks to a dedicated OS thread over a channel. The thread coalesces
//! each worker's contiguous chunks into buffers of `write_buffer` bytes and issues positioned
//! writes; it is the only place that writes the part file and advances the segments' durable
//! (`written`) frontier. Memory is bounded by an engine-wide byte budget (a semaphore): a
//! worker reserves budget before handing over a chunk and the permit is released once the
//! bytes hit the OS. When the budget is exhausted, workers stop reading their sockets and TCP
//! flow control slows the servers down.
//!
//! `flush(sync = true)` is the checkpoint barrier: it writes all buffered data, `fsync`s and
//! returns the segment states captured *after* the sync, so a persisted state never claims
//! bytes that are not durably on disk.

use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

use super::table::{SegmentTable, WorkerId};
use crate::error::EngineError;
use crate::resume::SegmentState;
use crate::storage;

/// Pending buffers are flushed when no new data arrived for this long.
const IDLE_FLUSH: Duration = Duration::from_millis(200);
/// EWMA write-op latency above which the writer enlarges coalescing buffers (HDD/USB seek reduction).
const SLOW_DISK_LATENCY_US: u64 = 25_000;
/// EWMA write-op latency above which the disk is considered saturated for adaptive connection control.
const SATURATED_DISK_LATENCY_US: u64 = 150_000;

/// Live I/O telemetry reported by a download's writer thread.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct WriterMetrics {
    /// Bytes currently buffered in memory awaiting disk writes.
    pub pending_bytes: u64,
    /// Smoothed per-write syscall latency in microseconds.
    pub write_latency_us: u64,
    /// Fraction `[0.0, 1.0]` of the engine write-memory budget currently in use.
    pub budget_pressure: f64,
    /// `true` when disk write latency or memory budget indicates storage saturation.
    pub saturated: bool,
    /// Total bytes written to the OS by this writer.
    pub total_written_bytes: u64,
    /// Number of positioned write operations issued.
    pub write_ops: u64,
}

#[derive(Default)]
struct WriterTelemetry {
    pending_bytes: AtomicU64,
    write_latency_ewma_us: AtomicU64,
    total_written_bytes: AtomicU64,
    write_ops: AtomicU64,
}

impl WriterTelemetry {
    fn record_write(&self, bytes: u64, elapsed: Duration) {
        let us = elapsed.as_micros().min(u64::MAX as u128) as u64;
        let prev = self.write_latency_ewma_us.load(Ordering::Relaxed);
        let next = if prev == 0 {
            us
        } else {
            // EWMA with alpha = 0.25 in integer arithmetic (no locks).
            (prev * 3 + us) / 4
        };
        self.write_latency_ewma_us.store(next, Ordering::Relaxed);
        self.total_written_bytes.fetch_add(bytes, Ordering::Relaxed);
        self.write_ops.fetch_add(1, Ordering::Relaxed);
    }
}

enum Msg {
    Chunk {
        worker: WorkerId,
        seg: usize,
        offset: u64,
        data: Bytes,
        permit: OwnedSemaphorePermit,
    },
    Flush {
        sync: bool,
        reply: oneshot::Sender<Result<Vec<SegmentState>, EngineError>>,
    },
    Close {
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    /// The file is about to be deleted: drop what's buffered and close it without syncing.
    Discard { reply: oneshot::Sender<()> },
}

struct Pending {
    worker: WorkerId,
    seg: usize,
    offset: u64,
    data: BytesMut,
    permit: Option<OwnedSemaphorePermit>,
}

/// Handle to a download's writer thread.
pub(crate) struct Writer {
    tx: Mutex<Option<mpsc::Sender<Msg>>>,
    budget: Arc<Semaphore>,
    budget_total: usize,
    failed: Arc<AtomicBool>,
    error: Arc<Mutex<Option<EngineError>>>,
    telemetry: Arc<WriterTelemetry>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Writer {
    /// Starts the writer thread for `file`.
    pub(crate) fn spawn(
        file: File,
        table: Arc<SegmentTable>,
        budget: Arc<Semaphore>,
        budget_total: usize,
        write_buffer: usize,
    ) -> std::io::Result<Arc<Writer>> {
        let (tx, rx) = mpsc::channel::<Msg>();
        let failed = Arc::new(AtomicBool::new(false));
        let error = Arc::new(Mutex::new(None));
        let telemetry = Arc::new(WriterTelemetry::default());
        let thread = {
            let (failed, error, budget, telemetry) = (
                failed.clone(),
                error.clone(),
                budget.clone(),
                telemetry.clone(),
            );
            std::thread::Builder::new()
                .name("jenzo-writer".into())
                .spawn(move || {
                    WriterThread {
                        file,
                        table,
                        budget,
                        budget_total,
                        write_buffer,
                        pending: Vec::new(),
                        failed,
                        error,
                        telemetry,
                    }
                    .run(rx)
                })?
        };
        Ok(Arc::new(Writer {
            tx: Mutex::new(Some(tx)),
            budget,
            budget_total,
            failed,
            error,
            telemetry,
            thread: Mutex::new(Some(thread)),
        }))
    }

    /// Snapshot of current storage/buffer pressure and write latency telemetry.
    pub(crate) fn metrics(&self) -> WriterMetrics {
        let pending_bytes = self.telemetry.pending_bytes.load(Ordering::Relaxed);
        let write_latency_us = self.telemetry.write_latency_ewma_us.load(Ordering::Relaxed);
        let avail = self.budget.available_permits().min(self.budget_total);
        let pressure = if self.budget_total == 0 {
            0.0
        } else {
            1.0 - (avail as f64 / self.budget_total as f64)
        };
        let saturated = pressure >= 0.75 || write_latency_us >= SATURATED_DISK_LATENCY_US;
        WriterMetrics {
            pending_bytes,
            write_latency_us,
            budget_pressure: pressure,
            saturated,
            total_written_bytes: self.telemetry.total_written_bytes.load(Ordering::Relaxed),
            write_ops: self.telemetry.write_ops.load(Ordering::Relaxed),
        }
    }

    /// The first write error, if any.
    pub(crate) fn error(&self) -> Option<EngineError> {
        if self.failed.load(Ordering::Acquire) {
            self.error.lock().expect("writer error lock").clone()
        } else {
            None
        }
    }

    fn sender(&self) -> Result<mpsc::Sender<Msg>, EngineError> {
        self.tx
            .lock()
            .expect("writer tx lock")
            .clone()
            .ok_or_else(|| EngineError::internal("writer already closed"))
    }

    /// Reserves memory budget for a chunk of `n` bytes (waits under memory pressure).
    pub(crate) async fn reserve(&self, n: usize) -> Result<OwnedSemaphorePermit, EngineError> {
        let n = n.clamp(1, self.budget_total) as u32;
        self.budget
            .clone()
            .acquire_many_owned(n)
            .await
            .map_err(|_| EngineError::internal("budget closed"))
    }

    /// Hands a chunk to the writer thread (never blocks).
    pub(crate) fn submit(
        &self,
        worker: WorkerId,
        seg: usize,
        offset: u64,
        data: Bytes,
        permit: OwnedSemaphorePermit,
    ) -> Result<(), EngineError> {
        if let Some(e) = self.error() {
            return Err(e);
        }
        let len = data.len() as u64;
        self.telemetry
            .pending_bytes
            .fetch_add(len, Ordering::Relaxed);
        let res = self.sender()?.send(Msg::Chunk {
            worker,
            seg,
            offset,
            data,
            permit,
        });
        if res.is_err() {
            self.telemetry
                .pending_bytes
                .fetch_sub(len, Ordering::Relaxed);
            return Err(self
                .error()
                .unwrap_or_else(|| EngineError::internal("writer thread stopped")));
        }
        Ok(())
    }

    /// Writes all buffered data (and `fsync`s with `sync`); returns the durable segment states
    /// captured after the flush.
    pub(crate) async fn flush(&self, sync: bool) -> Result<Vec<SegmentState>, EngineError> {
        let (reply, rx) = oneshot::channel();
        self.sender()?
            .send(Msg::Flush { sync, reply })
            .map_err(|_| self.closed_error())?;
        rx.await.map_err(|_| self.closed_error())?
    }

    /// Flushes, fsyncs, closes the file and joins the thread. Further submits fail.
    pub(crate) async fn close(&self) -> Result<(), EngineError> {
        let Ok(tx) = self.sender() else {
            return self.error().map_or(Ok(()), Err);
        };
        let (reply, rx) = oneshot::channel();
        let sent = tx.send(Msg::Close { reply }).is_ok();
        drop(tx);
        self.tx.lock().expect("writer tx lock").take();
        let result = if sent {
            rx.await.unwrap_or_else(|_| Err(self.closed_error()))
        } else {
            Err(self.closed_error())
        };
        let handle = self.thread.lock().expect("writer thread lock").take();
        if let Some(h) = handle {
            let _ = tokio::task::spawn_blocking(move || h.join()).await;
        }
        result
    }

    /// Closes the file without writing what's buffered or syncing it, and joins the thread: for a
    /// download that is cancelled and deleted. Flushing and fsyncing data that is deleted right
    /// after only made the cancel slow (seconds on a busy disk with a virus scanner).
    pub(crate) async fn discard(&self) {
        let Ok(tx) = self.sender() else {
            return;
        };
        let (reply, rx) = oneshot::channel();
        let sent = tx.send(Msg::Discard { reply }).is_ok();
        drop(tx);
        self.tx.lock().expect("writer tx lock").take();
        if sent {
            let _ = rx.await;
        }
        let handle = self.thread.lock().expect("writer thread lock").take();
        if let Some(h) = handle {
            let _ = tokio::task::spawn_blocking(move || h.join()).await;
        }
    }

    fn closed_error(&self) -> EngineError {
        self.error()
            .unwrap_or_else(|| EngineError::internal("writer thread stopped"))
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Closing the channel makes the thread flush and exit on its own.
        if let Ok(mut tx) = self.tx.lock() {
            tx.take();
        }
    }
}

struct WriterThread {
    file: File,
    table: Arc<SegmentTable>,
    budget: Arc<Semaphore>,
    budget_total: usize,
    write_buffer: usize,
    pending: Vec<Pending>,
    failed: Arc<AtomicBool>,
    error: Arc<Mutex<Option<EngineError>>>,
    telemetry: Arc<WriterTelemetry>,
}

impl WriterThread {
    fn effective_buffer(&self) -> usize {
        let latency = self.telemetry.write_latency_ewma_us.load(Ordering::Relaxed);
        if latency >= SLOW_DISK_LATENCY_US {
            // Slow / seek-heavy disk (HDD or USB): coalesce larger contiguous chunks to reduce
            // seek amplification while remaining bounded by the shared memory budget.
            self.write_buffer
                .saturating_mul(2)
                .min((self.budget_total / 8).max(self.write_buffer))
        } else {
            self.write_buffer
        }
    }

    fn clear_pending(&mut self) {
        let dropped: u64 = self.pending.iter().map(|p| p.data.len() as u64).sum();
        self.pending.clear();
        if dropped > 0 {
            self.telemetry
                .pending_bytes
                .fetch_sub(dropped, Ordering::Relaxed);
        }
    }

    fn run(mut self, rx: mpsc::Receiver<Msg>) {
        loop {
            let msg = if self.pending.is_empty() {
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                rx.recv_timeout(IDLE_FLUSH)
            };
            match msg {
                Ok(Msg::Chunk {
                    worker,
                    seg,
                    offset,
                    data,
                    permit,
                }) => {
                    if self.failed.load(Ordering::Acquire) {
                        self.telemetry
                            .pending_bytes
                            .fetch_sub(data.len() as u64, Ordering::Relaxed);
                        continue;
                    }
                    self.add(worker, seg, offset, data, permit);
                    // Under memory pressure, release everything we hold.
                    if self.budget.available_permits() < self.budget_total / 4 {
                        self.flush_all();
                    }
                }
                Ok(Msg::Flush { sync, reply }) => {
                    self.flush_all();
                    let r = self.check().and_then(|()| {
                        if sync {
                            self.file.sync_data().map_err(|e| self.fail(&e))?;
                        }
                        Ok(self.table.durable_states())
                    });
                    let _ = reply.send(r);
                }
                Ok(Msg::Close { reply }) => {
                    self.flush_all();
                    let r = self.check().and_then(|()| {
                        self.file.sync_all().map_err(|e| self.fail(&e))?;
                        storage::finish_file(&self.file);
                        Ok(())
                    });
                    let _ = reply.send(r);
                    return;
                }
                Ok(Msg::Discard { reply }) => {
                    // The buffers' budget permits are returned as they drop; the file closes when
                    // the thread ends.
                    self.clear_pending();
                    let _ = reply.send(());
                    return;
                }
                Err(RecvTimeoutError::Timeout) => self.flush_all(),
                Err(RecvTimeoutError::Disconnected) => {
                    self.flush_all();
                    return;
                }
            }
        }
    }

    fn check(&self) -> Result<(), EngineError> {
        if self.failed.load(Ordering::Acquire) {
            Err(self
                .error
                .lock()
                .expect("writer error lock")
                .clone()
                .unwrap_or_else(|| EngineError::internal("write failed")))
        } else {
            Ok(())
        }
    }

    fn fail(&self, e: &std::io::Error) -> EngineError {
        let err = EngineError::from_io(e, 0);
        let mut slot = self.error.lock().expect("writer error lock");
        if slot.is_none() {
            *slot = Some(err.clone());
        }
        self.failed.store(true, Ordering::Release);
        err
    }

    fn add(
        &mut self,
        worker: WorkerId,
        seg: usize,
        offset: u64,
        data: Bytes,
        permit: OwnedSemaphorePermit,
    ) {
        let target_buf = self.effective_buffer();
        if let Some(i) = self.pending.iter().position(|p| p.worker == worker) {
            let p = &mut self.pending[i];
            if p.seg == seg && p.offset + p.data.len() as u64 == offset {
                p.data.extend_from_slice(&data);
                match &mut p.permit {
                    Some(held) => held.merge(permit),
                    None => p.permit = Some(permit),
                }
                if p.data.len() >= target_buf {
                    let p = self.pending.swap_remove(i);
                    self.write(p);
                }
                return;
            }
            // Not contiguous (new segment or new position): write the old buffer first.
            let p = self.pending.swap_remove(i);
            self.write(p);
        }
        let mut buf = BytesMut::with_capacity(target_buf.max(data.len()));
        buf.extend_from_slice(&data);
        self.pending.push(Pending {
            worker,
            seg,
            offset,
            data: buf,
            permit: Some(permit),
        });
    }

    fn flush_all(&mut self) {
        for p in std::mem::take(&mut self.pending) {
            self.write(p);
        }
    }

    fn write(&mut self, p: Pending) {
        let len = p.data.len() as u64;
        if len > 0 {
            self.telemetry
                .pending_bytes
                .fetch_sub(len, Ordering::Relaxed);
        }
        if self.failed.load(Ordering::Acquire) || p.data.is_empty() {
            return;
        }
        let started = Instant::now();
        match storage::write_all_at(&self.file, &p.data, p.offset) {
            Ok(()) => {
                self.telemetry.record_write(len, started.elapsed());
                self.table.on_flushed(p.seg, p.offset, len);
            }
            Err(e) => {
                self.fail(&e);
                self.clear_pending();
            }
        }
        // `p.permit` is dropped here, returning the budget.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn coalesces_writes_and_reports_durable_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("w.jenzopart");
        let total = 3 << 20;
        let file = storage::create_part_file(&path, Some(total), true).unwrap();
        let table = Arc::new(SegmentTable::new(Some(total), 1 << 20, true));
        let budget = Arc::new(Semaphore::new(8 << 20));
        let w = Writer::spawn(file, table.clone(), budget.clone(), 8 << 20, 256 * 1024).unwrap();
        let (a, _) = table.acquire(0, false).unwrap();
        let data: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();
        let mut off = 0u64;
        for chunk in data.chunks(10_000) {
            let permit = w.reserve(chunk.len()).await.unwrap();
            let adv = table.advance(a.seg, 0, off, chunk.len() as u64);
            w.submit(
                0,
                a.seg,
                off,
                Bytes::copy_from_slice(&chunk[..adv.accept as usize]),
                permit,
            )
            .unwrap();
            off += adv.accept;
        }
        let states = w.flush(true).await.unwrap();
        assert_eq!(states[0].pos, total);
        assert_eq!(budget.available_permits(), 8 << 20, "budget fully returned");
        let metrics = w.metrics();
        assert_eq!(metrics.pending_bytes, 0);
        assert_eq!(metrics.total_written_bytes, total);
        assert!(metrics.write_ops >= 1);
        assert!(!metrics.saturated);
        w.close().await.unwrap();
        assert!(
            w.submit(
                0,
                0,
                0,
                Bytes::new(),
                budget.clone().acquire_owned().await.unwrap()
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), data);
    }

    /// A cancelled-and-deleted download: buffered data is dropped, the budget comes back, and the
    /// file is closed (Windows can delete it right away).
    #[tokio::test]
    async fn discard_drops_buffers_and_closes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.jenzopart");
        let total = 1 << 20;
        let file = storage::create_part_file(&path, Some(total), true).unwrap();
        let table = Arc::new(SegmentTable::new(Some(total), 1 << 20, true));
        let budget = Arc::new(Semaphore::new(4 << 20));
        let w = Writer::spawn(file, table.clone(), budget.clone(), 4 << 20, 1 << 20).unwrap();
        let (a, _) = table.acquire(0, false).unwrap();
        let permit = w.reserve(64 * 1024).await.unwrap();
        w.submit(0, a.seg, 0, Bytes::from(vec![7u8; 64 * 1024]), permit)
            .unwrap();
        w.discard().await;
        assert_eq!(budget.available_permits(), 4 << 20, "budget fully returned");
        assert!(
            w.submit(
                0,
                0,
                0,
                Bytes::new(),
                budget.clone().acquire_owned().await.unwrap()
            )
            .is_err()
        );
        std::fs::remove_file(&path).expect("the file is closed and can be deleted");
        // Discarding twice (or after close) is harmless.
        w.discard().await;
    }
}

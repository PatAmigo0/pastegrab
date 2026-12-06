//! One large file over several connections: workers steal chunks sequentially from the front
//! so writes stay near the file's valid data length on NTFS and no slow connection strands a tail.

use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Instant;

use pastegrab_app::ports::{Phase, ProgressSink};
use pastegrab_app::{Cancel, Failure};
use pastegrab_domain::job::FailureKind;
use ureq::Agent;

use crate::{BUFFER, REPORT_EVERY, io_failure, request_failure, sample};

const MIN_CHUNK: u64 = 2 * 1024 * 1024;
const MAX_CHUNK: u64 = 8 * 1024 * 1024;

/// Half-open byte range `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Chunk {
    start: u64,
    end: u64,
}

impl Chunk {
    const fn len(self) -> u64 {
        self.end - self.start
    }
}

/// Shared unclaimed suffix `[cursor, total)` of the file, handed out front-to-back.
struct Work {
    cursor: Mutex<u64>,
    total: u64,
    connections: u64,
    min_chunk: u64,
}

impl Work {
    /// Reserves the first chunk for the open stream and one initial chunk per extra worker.
    fn new(start: u64, total: u64, connections: usize) -> (Self, Option<Chunk>, Vec<Chunk>) {
        let count = u64::try_from(connections.max(1)).unwrap_or(1);
        let start = start.min(total);
        let min_chunk = ((total - start) / count).clamp(1, MIN_CHUNK);
        let work = Self {
            cursor: Mutex::new(start),
            total,
            connections: count,
            min_chunk,
        };
        let first = work.take_next();
        let mut initial = Vec::with_capacity(connections.saturating_sub(1));
        for _ in 1..connections {
            match work.take_next() {
                Some(chunk) => initial.push(chunk),
                None => break,
            }
        }
        (work, first, initial)
    }

    /// Claims the next sequential chunk `[start, end)` from the front.
    fn take_next(&self) -> Option<Chunk> {
        let mut cursor = self.cursor.lock().unwrap_or_else(PoisonError::into_inner);
        let rem = self.total.saturating_sub(*cursor);
        if rem == 0 {
            return None;
        }
        let mut size = (rem / self.connections)
            .clamp(self.min_chunk, MAX_CHUNK)
            .min(rem);
        // Absorb a tiny trailing sliver rather than issuing an extra range request.
        if rem - size < self.min_chunk {
            size = rem;
        }
        let start = *cursor;
        let end = start + size;
        *cursor = end;
        Some(Chunk { start, end })
    }
}

struct WorkerDone<'a> {
    remaining: &'a Mutex<usize>,
    changed: &'a Condvar,
}

impl Drop for WorkerDone<'_> {
    fn drop(&mut self) {
        let mut rem = self
            .remaining
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *rem = rem.saturating_sub(1);
        self.changed.notify_all();
    }
}

/// One file to fetch in ranges.
pub(crate) struct Split<'a> {
    pub(crate) agent: &'a Agent,
    pub(crate) url: &'a str,
    pub(crate) file: &'a Path,
    pub(crate) total: u64,
    pub(crate) connections: usize,
}

impl Split<'_> {
    /// Downloads the whole file; `first` already streams from byte 0, and `head` holds its first
    /// bytes.
    pub(crate) fn download(
        &self,
        first: impl Read + Send,
        head: &[u8],
        progress: &dyn ProgressSink,
        cancel: &Cancel,
    ) -> Result<(), Failure> {
        let file = File::create(self.file).map_err(|e| io_failure(&e, "creating the file"))?;
        file.set_len(self.total)
            .map_err(|e| io_failure(&e, "reserving space for the file"))?;
        let mut writer = BufWriter::with_capacity(BUFFER, file);
        writer
            .write_all(head)
            .map_err(|e| io_failure(&e, "writing the file"))?;
        let head_len = u64::try_from(head.len()).unwrap_or(u64::MAX);
        let done = AtomicU64::new(head_len);
        let aborted = AtomicBool::new(false);
        let (work, first_chunk, initial) = Work::new(head_len, self.total, self.connections);
        let worker_count = 1 + initial.len();
        let remaining = Mutex::new(worker_count);
        let changed = Condvar::new();
        let started = Instant::now();
        let file = thread::scope(|scope| {
            let mut workers = Vec::with_capacity(initial.len());
            let front_worker = scope.spawn(|| {
                let _done_guard = WorkerDone {
                    remaining: &remaining,
                    changed: &changed,
                };
                let result =
                    self.front_worker(first, writer, first_chunk, &work, &done, cancel, &aborted);
                if result.is_err() {
                    aborted.store(true, Ordering::Relaxed);
                }
                result
            });
            for chunk in initial {
                let (work, done, aborted, remaining, changed) =
                    (&work, &done, &aborted, &remaining, &changed);
                workers.push(scope.spawn(move || {
                    let _done_guard = WorkerDone { remaining, changed };
                    let result = self.range_worker(chunk, work, done, cancel, aborted);
                    if result.is_err() {
                        aborted.store(true, Ordering::Relaxed);
                    }
                    result
                }));
            }
            let mut guard = remaining.lock().unwrap_or_else(PoisonError::into_inner);
            while *guard > 0 {
                let (next, _) = changed
                    .wait_timeout(guard, REPORT_EVERY)
                    .unwrap_or_else(PoisonError::into_inner);
                guard = next;
                if *guard > 0 {
                    let sofar = done.load(Ordering::Relaxed);
                    progress.report(Phase::Download, sample(sofar, Some(self.total), started));
                }
            }
            drop(guard);
            let front = front_worker
                .join()
                .unwrap_or_else(|_| Err(Failure::internal("a download thread panicked")));
            for worker in workers {
                worker
                    .join()
                    .unwrap_or_else(|_| Err(Failure::internal("a download thread panicked")))?;
            }
            front
        })?;
        file.sync_all()
            .map_err(|e| io_failure(&e, "flushing the file"))?;
        progress.report(
            Phase::Download,
            sample(self.total, Some(self.total), started),
        );
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "shared buffers and stop flags across range chunks"
    )]
    fn front_worker(
        &self,
        mut first: impl Read,
        mut writer: BufWriter<File>,
        first_chunk: Option<Chunk>,
        work: &Work,
        done: &AtomicU64,
        cancel: &Cancel,
        aborted: &AtomicBool,
    ) -> Result<File, Failure> {
        let mut buf = vec![0; BUFFER];
        if let Some(chunk) = first_chunk {
            copy(
                &mut first,
                &mut writer,
                &mut buf,
                chunk.len(),
                done,
                cancel,
                aborted,
            )?;
        }
        // Release the initial open stream before taking range chunks on pooled connections.
        drop(first);
        while let Some(chunk) = work.take_next() {
            if cancel.is_cancelled() || aborted.load(Ordering::Relaxed) {
                return Err(Failure::internal("cancelled"));
            }
            self.fetch_range(&mut writer, &mut buf, chunk, done, cancel, aborted)?;
        }
        writer
            .into_inner()
            .map_err(|e| io_failure(e.error(), "flushing the file"))
    }

    fn range_worker(
        &self,
        first_chunk: Chunk,
        work: &Work,
        done: &AtomicU64,
        cancel: &Cancel,
        aborted: &AtomicBool,
    ) -> Result<(), Failure> {
        let file = OpenOptions::new()
            .write(true)
            .open(self.file)
            .map_err(|e| io_failure(&e, "opening the file"))?;
        let mut writer = BufWriter::with_capacity(BUFFER, file);
        let mut buf = vec![0; BUFFER];
        let mut next = Some(first_chunk);
        while let Some(chunk) = next {
            if cancel.is_cancelled() || aborted.load(Ordering::Relaxed) {
                return Err(Failure::internal("cancelled"));
            }
            self.fetch_range(&mut writer, &mut buf, chunk, done, cancel, aborted)?;
            next = work.take_next();
        }
        writer
            .flush()
            .map_err(|e| io_failure(&e, "flushing the file"))
    }

    fn fetch_range(
        &self,
        writer: &mut BufWriter<File>,
        buf: &mut [u8],
        chunk: Chunk,
        done: &AtomicU64,
        cancel: &Cancel,
        aborted: &AtomicBool,
    ) -> Result<(), Failure> {
        let mut response = self
            .agent
            .get(self.url)
            .header("Range", format!("bytes={}-{}", chunk.start, chunk.end - 1))
            .call()
            .map_err(request_failure)?;
        let served_from = response
            .headers()
            .get("content-range")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("bytes "))
            .and_then(|value| value.split('-').next())
            .and_then(|value| value.parse::<u64>().ok());
        if response.status().as_u16() != 206 || served_from != Some(chunk.start) {
            return Err(Failure::new(
                FailureKind::Network,
                format!(
                    "the server didn't serve bytes {} to {}",
                    chunk.start, chunk.end
                ),
            ));
        }
        writer
            .seek(SeekFrom::Start(chunk.start))
            .map_err(|e| io_failure(&e, "seeking in the file"))?;
        copy(
            &mut response.body_mut().as_reader(),
            writer,
            buf,
            chunk.len(),
            done,
            cancel,
            aborted,
        )
    }
}

/// Copies exactly `len` bytes from `from` into `to`, counting them in `done`.
fn copy(
    from: &mut impl Read,
    to: &mut BufWriter<File>,
    buf: &mut [u8],
    len: u64,
    done: &AtomicU64,
    cancel: &Cancel,
    aborted: &AtomicBool,
) -> Result<(), Failure> {
    let mut left = len;
    while left > 0 {
        if cancel.is_cancelled() || aborted.load(Ordering::Relaxed) {
            return Err(Failure::internal("cancelled"));
        }
        let want = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
        let n = match from.read(&mut buf[..want]) {
            Ok(0) => {
                return Err(Failure::new(
                    FailureKind::Network,
                    "the connection closed early",
                ));
            }
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Failure::new(FailureKind::Network, e.to_string())),
        };
        to.write_all(&buf[..n])
            .map_err(|e| io_failure(&e, "writing the file"))?;
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        left = left.saturating_sub(n);
        done.fetch_add(n, Ordering::Relaxed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Chunk, MAX_CHUNK, MIN_CHUNK, Work};

    #[test]
    fn small_split_hands_out_four_contiguous_chunks_from_the_front() {
        let (work, first, mut chunks) = Work::new(64, 3_000_000, 4);
        assert_eq!(chunks.len(), 3);
        assert_eq!(work.take_next(), None);
        let first = first.expect("first chunk");
        assert_eq!(first.start, 64);
        chunks.insert(0, first);
        let mut cursor = 64;
        for chunk in chunks {
            assert_eq!(chunk.start, cursor);
            assert!(chunk.end > chunk.start);
            cursor = chunk.end;
        }
        assert_eq!(cursor, 3_000_000);
    }

    #[test]
    fn large_split_advances_sequentially_from_front_and_covers_every_byte_once() {
        let total = 164_088_517;
        let (work, first, mut chunks) = Work::new(64, total, 4);
        let first = first.expect("first chunk");
        assert_eq!(
            first,
            Chunk {
                start: 64,
                end: 64 + MAX_CHUNK
            }
        );
        assert_eq!(chunks.len(), 3);
        // Workers stay right behind the front rather than jumping to the end of the file.
        assert_eq!(
            chunks[0],
            Chunk {
                start: 64 + MAX_CHUNK,
                end: 64 + 2 * MAX_CHUNK
            }
        );
        chunks.insert(0, first);
        while let Some(chunk) = work.take_next() {
            assert!((MIN_CHUNK..=MAX_CHUNK + MIN_CHUNK).contains(&chunk.len()));
            chunks.push(chunk);
        }
        let mut cursor = 64;
        for chunk in chunks {
            assert_eq!(chunk.start, cursor);
            assert!(chunk.end > chunk.start);
            cursor = chunk.end;
        }
        assert_eq!(cursor, total);
    }
}

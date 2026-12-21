//! Reuse at most seven helpers per calling thread for large, single-year scans.
//! There is no global queue and each call joins its work before borrowing ends.
use super::{Fail, Rows, Year, ETS_E_INTERNAL};
use std::ops::Range;
use std::sync::mpsc::{self, Receiver, Sender};

type Answer = Result<Year, Fail>;
struct Job<'a> {
    rows: Rows<'a>,
    year: i32,
    offset: usize,
    valid: Range<i32>,
    done: Sender<Answer>,
}

impl Job<'_> {
    fn run(&self) -> Answer {
        let mut year = Year::new(self.year)?;
        self.rows.scan(
            std::slice::from_mut(&mut year),
            self.valid.clone(),
            self.offset,
        )?;
        Ok(year)
    }
}

struct Pool {
    pid: u32,
    senders: Vec<Sender<Job<'static>>>,
}

impl Pool {
    fn new() -> Self {
        let mut senders = Vec::new();
        let workers = if cfg!(miri) {
            2
        } else {
            std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
        };
        for _ in 1..workers {
            let (tx, rx) = mpsc::channel::<Job<'static>>();
            if std::thread::Builder::new()
                .spawn(move || {
                    while let Ok(job) = rx.recv() {
                        // Finish reading and release every borrowed field BEFORE
                        // signalling, including on unwinding (done is last).
                        let result = job.run();
                        let Job { done, .. } = job;
                        let _ = done.send(result);
                    }
                })
                .is_ok()
            {
                senders.push(tx);
            }
        }
        Self {
            pid: std::process::id(),
            senders,
        }
    }
}

thread_local! {static POOL:Pool=Pool::new();}

// Never expose a guard to callers: forgetting one would let input storage die
// before its reader. A disconnected sender also means that reader has exited.
struct Pending(Option<Receiver<Answer>>);
impl Pending {
    fn wait(&mut self) -> Answer {
        let answer = self.0.as_ref().and_then(|rx| rx.recv().ok());
        self.0 = None;
        answer.ok_or_else(|| Fail::new(ETS_E_INTERNAL, "holding worker failed"))?
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        if self.0.is_some() {
            let _ = self.wait();
        }
    }
}

pub(super) fn scan(rows: &Rows<'_>, year: &mut Year, valid: Range<i32>) -> Result<(), Fail> {
    POOL.try_with(|pool| {
        if pool.pid != std::process::id() || pool.senders.is_empty() {
            return rows.scan(std::slice::from_mut(year), valid.clone(), 0);
        }
        let len = rows
            .dates
            .len()
            .div_ceil(pool.senders.len().saturating_add(1));
        let mut pending = Vec::with_capacity(pool.senders.len());
        for (tx, start) in pool
            .senders
            .iter()
            .zip((len..rows.dates.len()).step_by(len))
        {
            let (done, rx) = mpsc::channel();
            let job = Job {
                rows: rows.part(start..start.saturating_add(len).min(rows.dates.len())),
                year: year.year,
                offset: start,
                valid: valid.clone(),
                done,
            };
            pending.push(Pending(Some(rx)));
            // SAFETY: the private guard is installed before sending. Every exit,
            // even early error or panic, blocks until this job has stopped using
            // the immutable slices. No reference is returned or cached by run().
            let job = unsafe { std::mem::transmute::<Job<'_>, Job<'static>>(job) };
            if tx.send(job).is_err() {
                return rows.scan(std::slice::from_mut(year), valid.clone(), 0);
            }
        }
        rows.part(0..len)
            .scan(std::slice::from_mut(year), valid.clone(), 0)?;
        for job in &mut pending {
            year.merge(&job.wait()?)?;
        }
        Ok(())
    })
    .unwrap_or_else(|_| rows.scan(std::slice::from_mut(year), valid, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_refusal_waits_for_helpers_before_reusing_buffers() {
        let mut kg = [1i64; 64];
        let dates = [20819; 64];
        let certificates = [1; 64];
        for bad in [Some(0), Some(63), None] {
            kg.fill(1);
            if let Some(i) = bad {
                kg[i] = -1;
            }
            let rows = Rows {
                dates: &dates,
                known: &[],
                certificates: &certificates,
                mass: &kg,
                forecast: false,
            };
            let mut y = Year::new(2027).unwrap();
            let answer = scan(&rows, &mut y, 0..30000);
            if let Some(i) = bad {
                assert!(answer.unwrap_err().message.contains(&format!("row {i},")));
            } else {
                answer.unwrap();
                assert_eq!(y.days[0].mass, 64);
            }
        }
    }
}

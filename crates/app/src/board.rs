//! What a window shows: a row per job and the card for probed jobs that wait for the download
//! button. It holds no text; the view turns kinds and numbers into words.

use std::path::PathBuf;

use pastegrab_domain::job::{JobId, JobState};
use pastegrab_domain::plan::{FetchPlan, PlanError};
use pastegrab_domain::profile::ProfileKind;

use crate::failure::Failure;
use crate::ports::{Phase, Progress, ViewUpdate};

/// One job as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The job.
    pub id: JobId,
    /// The cleaned link.
    pub url: String,
    /// The profile the job follows.
    pub profile: ProfileKind,
    /// The video's title, once the probe names it.
    pub title: Option<String>,
    /// Seconds, when the site says.
    pub duration: Option<u32>,
    /// Where the job is.
    pub state: JobState,
    /// The formats the planner picked.
    pub plan: Option<FetchPlan>,
    /// Why the chosen profile finds nothing in this source.
    pub no_plan: Option<PlanError>,
    /// The latest numbers of the running step.
    pub progress: Option<(Phase, Progress)>,
    /// The finished file.
    pub file: Option<PathBuf>,
    /// Size of the finished file on disk, in bytes.
    pub file_size: Option<u64>,
    /// Why the job stopped.
    pub failure: Option<Failure>,
}

impl Row {
    /// The title, or the link before the probe.
    #[must_use]
    pub fn name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.url)
    }

    /// Thousandths of the running step done, once the step knows its size.
    #[must_use]
    pub fn permille(&self) -> Option<u16> {
        let (_, progress) = self.progress?;
        let total = progress.total.filter(|&total| total > 0)?;
        let share = progress.done.min(total).saturating_mul(1000) / total;
        Some(u16::try_from(share).unwrap_or(1000))
    }
}

/// What an update changed, so the view redraws only that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The row at this index.
    Row(usize),
    /// A new row at the end.
    Added,
    /// The paste held no link.
    NoLinks,
    /// An update for a job the board doesn't know.
    Nothing,
}

/// How far the work in hand has come, for the taskbar button and the sleep timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    /// Nothing runs, and nothing waits for a step that will start on its own.
    Idle,
    /// Work runs, and no running step knows its size yet.
    Busy,
    /// The running steps that know their size are this many thousandths done, on average.
    Permille(u16),
}

/// Every job, oldest first.
#[derive(Debug, Default)]
pub struct Board {
    rows: Vec<Row>,
}

impl Board {
    /// Applies one update from the core.
    pub fn apply(&mut self, update: ViewUpdate) -> Change {
        match update {
            ViewUpdate::Added { id, url, profile } => {
                self.rows.push(Row {
                    id,
                    url,
                    profile,
                    title: None,
                    duration: None,
                    state: JobState::Queued,
                    plan: None,
                    no_plan: None,
                    progress: None,
                    file: None,
                    file_size: None,
                    failure: None,
                });
                Change::Added
            }
            ViewUpdate::NoLinks => Change::NoLinks,
            ViewUpdate::State { id, state } => self.edit(id, |row| {
                row.state = state;
                if state.running().is_none() {
                    row.progress = None;
                }
                if state == JobState::Queued {
                    row.failure = None;
                    row.file = None;
                    row.file_size = None;
                }
            }),
            ViewUpdate::Planned {
                id,
                title,
                profile,
                duration,
                plan,
            } => self.edit(id, |row| {
                row.title = Some(title);
                row.profile = profile;
                row.duration = duration;
                row.plan = Some(plan);
                row.no_plan = None;
            }),
            ViewUpdate::NoPlan {
                id,
                title,
                profile,
                duration,
                reason,
            } => self.edit(id, |row| {
                row.title = Some(title);
                row.profile = profile;
                row.duration = duration;
                row.plan = None;
                row.no_plan = Some(reason);
            }),
            ViewUpdate::Finished { id, file, size } => self.edit(id, |row| {
                row.file = Some(file);
                row.file_size = size;
            }),
            ViewUpdate::Failed { id, failure } => self.edit(id, |row| row.failure = Some(failure)),
        }
    }

    /// The latest numbers of a job's running step.
    pub fn progress(&mut self, id: JobId, phase: Phase, progress: Progress) -> Change {
        self.edit(id, |row| row.progress = Some((phase, progress)))
    }

    /// Every row, oldest first.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Steps that run or will start on their own; a job waiting for the download button is idle.
    #[must_use]
    pub fn activity(&self) -> Activity {
        let mut active = false;
        let (mut sum, mut known) = (0_u64, 0_u64);
        for row in &self.rows {
            let pending = matches!(row.state, JobState::Queued | JobState::Fetched);
            if row.state.running().is_none() && !pending {
                continue;
            }
            active = true;
            if let Some(share) = row.permille() {
                sum += u64::from(share);
                known += 1;
            }
        }
        match (active, known) {
            (false, _) => Activity::Idle,
            (true, 0) => Activity::Busy,
            (true, n) => Activity::Permille(u16::try_from(sum / n).unwrap_or(1000)),
        }
    }

    /// Whether any row has ended: done, failed or cancelled.
    #[must_use]
    pub fn has_ended(&self) -> bool {
        self.rows.iter().any(|row| row.state.is_over())
    }

    /// Drops the rows that ended and returns how many; their files stay where they are.
    pub fn clear_ended(&mut self) -> usize {
        let before = self.rows.len();
        self.rows.retain(|row| !row.state.is_over());
        before - self.rows.len()
    }

    /// Probed jobs that wait for the download button, newest first.
    pub fn waiting(&self) -> impl Iterator<Item = &Row> {
        self.rows
            .iter()
            .rev()
            .filter(|row| row.state == JobState::Ready)
    }

    fn edit(&mut self, id: JobId, change: impl FnOnce(&mut Row)) -> Change {
        match self
            .rows
            .iter_mut()
            .enumerate()
            .find(|(_, row)| row.id == id)
        {
            Some((index, row)) => {
                change(row);
                Change::Row(index)
            }
            None => Change::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pastegrab_domain::job::{FailureKind, JobId, JobState};
    use pastegrab_domain::plan::PlanError;
    use pastegrab_domain::profile::ProfileKind;

    use super::{Activity, Board, Change};
    use crate::failure::Failure;
    use crate::ports::{Phase, Progress, ViewUpdate};

    fn added(board: &mut Board, id: u64) {
        let url = format!("https://youtu.be/{id}");
        let profile = ProfileKind::Video;
        board.apply(ViewUpdate::Added {
            id: JobId(id),
            url,
            profile,
        });
    }

    fn state(board: &mut Board, id: u64, state: JobState) -> Change {
        board.apply(ViewUpdate::State {
            id: JobId(id),
            state,
        })
    }

    #[test]
    fn a_probed_job_waits_on_the_card_until_it_runs() {
        let mut board = Board::default();
        added(&mut board, 1);
        added(&mut board, 2);
        assert_eq!(board.rows()[0].name(), "https://youtu.be/1");
        let change = board.apply(ViewUpdate::NoPlan {
            id: JobId(2),
            title: "Забег".into(),
            profile: ProfileKind::Audio,
            duration: Some(9664),
            reason: PlanError::NoAudio,
        });
        assert_eq!(board.rows()[1].duration, Some(9664));
        assert_eq!(board.rows()[1].profile, ProfileKind::Audio);
        assert_eq!(change, Change::Row(1));
        state(&mut board, 2, JobState::Ready);
        let waiting: Vec<&str> = board.waiting().map(super::Row::name).collect();
        assert_eq!(waiting, ["Забег"]);
        state(&mut board, 2, JobState::Fetching);
        assert_eq!(board.waiting().count(), 0);
    }

    #[test]
    fn progress_belongs_to_the_running_step_and_a_retry_starts_clean() {
        let mut board = Board::default();
        added(&mut board, 1);
        state(&mut board, 1, JobState::Fetching);
        let numbers = Progress {
            done: 5,
            total: Some(10),
            ..Progress::default()
        };
        assert_eq!(
            board.progress(JobId(1), Phase::Download, numbers),
            Change::Row(0)
        );
        state(&mut board, 1, JobState::Fetched);
        assert_eq!(board.rows()[0].progress, None);
        board.apply(ViewUpdate::Failed {
            id: JobId(1),
            failure: Failure::new(FailureKind::Network, "reset"),
        });
        state(&mut board, 1, JobState::Queued);
        assert_eq!(board.rows()[0].failure, None);
        let done = PathBuf::from("/videos/Забег.mp4");
        board.apply(ViewUpdate::Finished {
            id: JobId(1),
            file: done.clone(),
            size: Some(4096),
        });
        assert_eq!(board.rows()[0].file, Some(done));
        assert_eq!(board.rows()[0].file_size, Some(4096));
        assert_eq!(
            board.progress(JobId(9), Phase::Download, numbers),
            Change::Nothing
        );
    }

    #[test]
    fn activity_averages_the_running_steps_and_ignores_held_jobs() {
        let mut board = Board::default();
        assert_eq!(board.activity(), Activity::Idle);
        added(&mut board, 1);
        assert_eq!(board.activity(), Activity::Busy);
        state(&mut board, 1, JobState::Ready);
        assert_eq!(board.activity(), Activity::Idle);
        added(&mut board, 2);
        for id in [1, 2] {
            state(&mut board, id, JobState::Fetching);
        }
        assert_eq!(board.activity(), Activity::Busy);
        let numbers = |done| Progress {
            done,
            total: Some(1000),
            ..Progress::default()
        };
        board.progress(JobId(1), Phase::Download, numbers(200));
        assert_eq!(board.activity(), Activity::Permille(200));
        board.progress(JobId(2), Phase::Download, numbers(1600));
        assert_eq!(board.activity(), Activity::Permille(600));
        state(&mut board, 1, JobState::Done);
        state(&mut board, 2, JobState::Failed(FailureKind::Network));
        assert_eq!(board.activity(), Activity::Idle);
    }

    #[test]
    fn a_row_knows_its_share_only_while_a_step_with_a_size_runs() {
        let mut board = Board::default();
        added(&mut board, 1);
        state(&mut board, 1, JobState::Fetching);
        assert_eq!(board.rows()[0].permille(), None);
        let numbers = Progress {
            done: 1,
            total: Some(3),
            ..Progress::default()
        };
        board.progress(JobId(1), Phase::Download, numbers);
        assert_eq!(board.rows()[0].permille(), Some(333));
        state(&mut board, 1, JobState::Fetched);
        assert_eq!(board.rows()[0].permille(), None);
    }

    #[test]
    fn clearing_drops_ended_rows_and_keeps_live_ones() {
        let mut board = Board::default();
        for id in 1..=4 {
            added(&mut board, id);
        }
        state(&mut board, 1, JobState::Done);
        state(&mut board, 2, JobState::Failed(FailureKind::Network));
        state(&mut board, 3, JobState::Fetching);
        assert!(board.has_ended());
        assert_eq!(board.clear_ended(), 2);
        let left: Vec<u64> = board.rows().iter().map(|row| row.id.0).collect();
        assert_eq!(left, [3, 4]);
        assert!(!board.has_ended());
        assert_eq!(state(&mut board, 1, JobState::Done), Change::Nothing);
    }
}

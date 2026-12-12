//! The job registry (TRD 1.4 sections 21 and 23; DEF-8 option A, D-123).
//!
//! Every long-running command registers its job through
//! [`crate::commands::JobGuard`]. The registry keeps each job's operation,
//! state and progress (segments done out of segments total), for the job
//! while it runs and for the most recent finished jobs. A `job-progress` event
//! is emitted as the progress changes. Nothing here carries document content:
//! a job is described by its id, operation, state and two counts.

use std::collections::VecDeque;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::document::Session;
use crate::engine::pipeline::CancelToken;
use crate::error::{RedactifyError, Result};

/// How many finished jobs the registry remembers.
pub const FINISHED_JOBS_KEPT: usize = 32;

/// The event name the frontend listens to.
pub const PROGRESS_EVENT: &str = "job-progress";

/// What a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobOperation {
    Scan,
    Redact,
    Verify,
    Restore,
}

/// Where a job is (TRD 1.4 section 21). `Queued` and `Cancelling` are not
/// produced: a job starts running when its command is called, and a
/// cancellation takes effect at the next segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    Completed,
    Failed,
    Cancelled,
}

/// A job's status, as queried or as sent with a progress event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobStatus {
    pub job_id: String,
    pub operation: JobOperation,
    pub state: JobState,
    /// Segments processed so far.
    pub done: u64,
    /// Segments to process; 0 while unknown (progress is then indeterminate).
    pub total: u64,
}

/// One registry entry. A running job reads its progress live from its token.
pub struct JobRecord {
    pub status: JobStatus,
    pub token: Option<CancelToken>,
}

/// Where progress events go. Set once at start-up (the Tauri event bus); a
/// session without one (tests, the service layer) emits nothing.
pub type ProgressSink = Arc<dyn Fn(&JobStatus) + Send + Sync>;

fn live(record: &JobRecord) -> JobStatus {
    let mut status = record.status.clone();
    if let Some(token) = &record.token {
        let (done, total) = token.progress();
        status.done = done;
        status.total = total;
    }
    status
}

/// Record a new running job and wire its token's progress to the sink.
pub(crate) fn start(
    session: &Session,
    job_id: &str,
    operation: JobOperation,
    token: &CancelToken,
) -> Result<()> {
    let status = JobStatus {
        job_id: job_id.to_string(),
        operation,
        state: JobState::Running,
        done: 0,
        total: 0,
    };
    let sink = session
        .progress_sink
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?
        .clone();
    if let Some(sink) = sink {
        let template = status.clone();
        token.on_progress(Arc::new(move |done, total| {
            sink(&JobStatus {
                done,
                total,
                ..template.clone()
            });
        }));
    }
    let mut records = session
        .job_records
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    records.retain(|record| record.status.job_id != job_id);
    records.push_back(JobRecord {
        status,
        token: Some(token.clone()),
    });
    trim(&mut records);
    Ok(())
}

/// Close a job: its final state and counts are kept, its token is dropped.
pub(crate) fn finish(session: &Session, job_id: &str, completed: bool) {
    let sink = session
        .progress_sink
        .lock()
        .ok()
        .and_then(|sink| sink.clone());
    let Ok(mut records) = session.job_records.lock() else {
        return;
    };
    let Some(record) = records
        .iter_mut()
        .rev()
        .find(|record| record.status.job_id == job_id)
    else {
        return;
    };
    let mut status = live(record);
    let cancelled = record.token.as_ref().is_some_and(CancelToken::is_cancelled);
    status.state = if cancelled {
        JobState::Cancelled
    } else if completed {
        JobState::Completed
    } else {
        JobState::Failed
    };
    record.status = status.clone();
    record.token = None;
    trim(&mut records);
    drop(records);
    if let Some(sink) = sink {
        sink(&status);
    }
}

fn trim(records: &mut VecDeque<JobRecord>) {
    while records
        .iter()
        .filter(|record| record.token.is_none())
        .count()
        > FINISHED_JOBS_KEPT
    {
        if let Some(at) = records.iter().position(|record| record.token.is_none()) {
            records.remove(at);
        } else {
            break;
        }
    }
}

/// The status of one job, if the registry knows it.
pub fn get_job_status_impl(job_id: &str, session: &Session) -> Result<Option<JobStatus>> {
    let records = session
        .job_records
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    Ok(records
        .iter()
        .rev()
        .find(|record| record.status.job_id == job_id)
        .map(live))
}

/// Every job the registry knows, oldest first.
pub fn list_jobs_impl(session: &Session) -> Result<Vec<JobStatus>> {
    let records = session
        .job_records
        .lock()
        .map_err(|_| RedactifyError::CommandNotPermitted)?;
    Ok(records.iter().map(live).collect())
}

/// Query one job's status (D-123).
#[tauri::command]
pub fn get_job_status(
    job_id: String,
    session: State<'_, Session>,
) -> std::result::Result<Option<JobStatus>, crate::error::ErrorPayload> {
    get_job_status_impl(&job_id, &session).map_err(Into::into)
}

/// List the running and recently finished jobs (D-123).
#[tauri::command]
pub fn list_jobs(
    session: State<'_, Session>,
) -> std::result::Result<Vec<JobStatus>, crate::error::ErrorPayload> {
    list_jobs_impl(&session).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::JobGuard;
    use std::sync::Mutex;

    #[test]
    fn a_job_is_running_then_completed_failed_or_cancelled_with_its_counts() {
        let session = Session::default();
        {
            let (token, guard) = JobGuard::register(&session, "j1", JobOperation::Scan).unwrap();
            token.set_total(4);
            token.advance();
            let status = get_job_status_impl("j1", &session).unwrap().unwrap();
            assert_eq!(
                (status.state, status.done, status.total),
                (JobState::Running, 1, 4)
            );
            guard.complete();
        }
        assert_eq!(
            get_job_status_impl("j1", &session).unwrap().unwrap().state,
            JobState::Completed
        );
        {
            let _ = JobGuard::register(&session, "j2", JobOperation::Redact).unwrap();
        }
        assert_eq!(
            get_job_status_impl("j2", &session).unwrap().unwrap().state,
            JobState::Failed
        );
        {
            let (token, guard) = JobGuard::register(&session, "j3", JobOperation::Verify).unwrap();
            token.cancel();
            guard.complete();
        }
        assert_eq!(
            get_job_status_impl("j3", &session).unwrap().unwrap().state,
            JobState::Cancelled
        );
        assert_eq!(list_jobs_impl(&session).unwrap().len(), 3);
        assert!(get_job_status_impl("unknown", &session).unwrap().is_none());
    }

    #[test]
    fn progress_reaches_the_sink_and_finished_jobs_are_bounded() {
        let session = Session::default();
        let seen: Arc<Mutex<Vec<(u64, u64, JobState)>>> = Arc::default();
        let into = seen.clone();
        *session.progress_sink.lock().unwrap() = Some(Arc::new(move |status: &JobStatus| {
            into.lock()
                .unwrap()
                .push((status.done, status.total, status.state))
        }));
        {
            let (token, guard) = JobGuard::register(&session, "p", JobOperation::Scan).unwrap();
            token.set_total(2);
            token.advance();
            token.advance();
            guard.complete();
        }
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.last(), Some(&(2, 2, JobState::Completed)));
        assert!(seen.contains(&(1, 2, JobState::Running)), "{seen:?}");
        for index in 0..(FINISHED_JOBS_KEPT + 5) {
            let id = format!("n{index}");
            let (_token, guard) = JobGuard::register(&session, &id, JobOperation::Scan).unwrap();
            guard.complete();
        }
        assert_eq!(list_jobs_impl(&session).unwrap().len(), FINISHED_JOBS_KEPT);
    }
}

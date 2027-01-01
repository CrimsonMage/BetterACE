use super::*;
use bace_db_journal::game::routine_prefix;

// The scheduler has already chosen the oldest routine. Stop at the
// first barrier and never wait for another ticket to fill a group.
pub(super) fn count(first: &Request, pending: &mut VecDeque<Request>) -> usize {
    pending
        .make_contiguous()
        .sort_unstable_by_key(|r| (r.deadline(), r.order));
    routine_prefix(
        std::iter::once(first)
            .chain(pending.iter())
            .map_while(|r| r.owned_batch.as_ref()),
    )
}

pub(super) async fn dispatch(
    backend: &impl SaveBackend,
    first: Request,
    pending: &mut VecDeque<Request>,
    count: usize,
    timeout: Duration,
    summary: &mut SaveWorkerSummary,
) {
    let start = Instant::now();
    let mut requests: Vec<_> = std::iter::once(first)
        .chain(pending.drain(..count - 1))
        .collect();
    let batches = requests
        .iter_mut()
        .map(|r| r.owned_batch.take().expect("validated routine prefix"))
        .collect();
    let results = match tokio::time::timeout(timeout, backend.owned_group(batches)).await {
        Ok(Ok(results)) if results.len() == count => results,
        Ok(Ok(_)) => vec![
            Err(SaveFailure::Storage {
                message: "routine group reply count mismatch".into(),
                uncertain: true,
            });
            count
        ],
        Ok(Err(error)) => vec![Err(error); count],
        Err(_) => vec![Err(SaveFailure::Timeout); count],
    };
    for (request, result) in requests.into_iter().zip(results) {
        let late = request
            .deadline()
            .map_or(Duration::ZERO, |d| start.saturating_duration_since(d));
        complete(request, result.map(WriteOutcome::Routine), late, summary);
    }
}

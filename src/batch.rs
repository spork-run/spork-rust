use std::future::Future;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// Run an async worker across items with bounded concurrency while preserving input order.
/// Cancels remaining tasks immediately if any worker returns `Err`.
pub async fn batch<T, R, E, F, Fut>(
    items: Vec<T>,
    concurrency: usize,
    worker: F,
) -> Result<Vec<R>, E>
where
    T: Send + 'static,
    R: Send + 'static,
    E: Send + 'static,
    F: Fn(T) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<R, E>> + Send + 'static,
{
    let len = items.len();
    if len == 0 {
        return Ok(Vec::new());
    }
    let sem = Arc::new(Semaphore::new(concurrency.max(1)));
    let worker = Arc::new(worker);
    let mut set = JoinSet::new();
    let mut iter = items.into_iter().enumerate();

    // Seed up to `concurrency` tasks, then spawn each next item only as one completes.
    for _ in 0..concurrency.max(1).min(len) {
        if let Some((idx, item)) = iter.next() {
            let permit = sem.clone().acquire_owned().await.expect("semaphore open");
            let w = worker.clone();
            set.spawn(async move {
                let _permit = permit;
                (idx, w(item).await)
            });
        }
    }

    let mut slots: Vec<Option<R>> = (0..len).map(|_| None).collect();
    while let Some(joined) = set.join_next().await {
        let (idx, res) = joined.expect("batch worker panicked");
        match res {
            Ok(val) => {
                slots[idx] = Some(val);
                if let Some((next_idx, next_item)) = iter.next() {
                    let permit = sem.clone().acquire_owned().await.expect("semaphore open");
                    let w = worker.clone();
                    set.spawn(async move {
                        let _permit = permit;
                        (next_idx, w(next_item).await)
                    });
                }
            }
            Err(err) => {
                set.abort_all();
                return Err(err);
            }
        }
    }

    Ok(slots
        .into_iter()
        .map(|v| v.expect("all slots filled"))
        .collect())
}

/// Run an async worker across items with bounded concurrency, preserving every
/// item's `Result<R, E>` in input order so one failure never discards paid results.
pub async fn batch_settled<T, R, E, F, Fut>(
    items: Vec<T>,
    concurrency: usize,
    worker: F,
) -> Vec<Result<R, E>>
where
    T: Send + 'static,
    R: Send + 'static,
    E: Send + 'static,
    F: Fn(T) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<R, E>> + Send + 'static,
{
    let len = items.len();
    if len == 0 {
        return Vec::new();
    }
    let sem = Arc::new(Semaphore::new(concurrency.max(1)));
    let worker = Arc::new(worker);
    let mut set = JoinSet::new();

    for (idx, item) in items.into_iter().enumerate() {
        let sem = sem.clone();
        let w = worker.clone();
        set.spawn(async move {
            let _permit = sem.acquire_owned().await.expect("semaphore open");
            (idx, w(item).await)
        });
    }

    let mut slots: Vec<Option<Result<R, E>>> = (0..len).map(|_| None).collect();
    while let Some(joined) = set.join_next().await {
        let (idx, res) = joined.expect("batch_settled worker panicked");
        slots[idx] = Some(res);
    }

    slots
        .into_iter()
        .map(|v| v.expect("all slots filled"))
        .collect()
}

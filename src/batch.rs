use std::future::Future;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// Run an async worker across items with bounded concurrency while preserving input order.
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
    let sem = Arc::new(Semaphore::new(concurrency.max(1)));
    let worker = Arc::new(worker);
    let mut handles = Vec::with_capacity(items.len());
    for item in items {
        let permit = sem.clone().acquire_owned().await.expect("semaphore open");
        let w = worker.clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            w(item).await
        }));
    }
    let mut out = Vec::with_capacity(handles.len());
    for handle in handles {
        let res = handle.await.expect("batch worker panicked")?;
        out.push(res);
    }
    Ok(out)
}

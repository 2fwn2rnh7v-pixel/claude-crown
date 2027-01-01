# Async with Tokio

Contents: [Model](#model) · [Trap → fix](#trap--fix) · [Background tasks with an owner](#background-tasks-with-an-owner) · [Bounded parallel work](#bounded-parallel-work) · [select! and cancellation](#select-and-cancellation) · [Shared state](#shared-state) · [Future is not Send](#future-is-not-send)

## Model

- A future does nothing until it is awaited or spawned. Dropping it cancels it at its last `.await`.
- A task gives up its thread only at `.await`. Work of more than about 100 µs between two awaits blocks others.
- `join!` runs futures in one task (they may borrow). `spawn` makes a new task (`'static + Send`, real parallelism).
- Async is for waiting on many things. For computing use threads or rayon. A tool that reads three files needs no Tokio.

## Trap → fix

| Trap | Fix |
|---|---|
| `tokio::spawn(..)` with the handle thrown away: panics vanish, shutdown kills the work | `JoinSet` or `TaskTracker` with a `CancellationToken` |
| awaiting in a loop although the calls are independent | `try_join!`, `JoinSet`, `buffer_unordered(n)` |
| `join_all` over user-sized input | a limit: `buffer_unordered(n)` or `Semaphore` |
| `std::fs`, password hashing, big JSON, PDF, image work in a handler | `spawn_blocking`; for long computing rayon plus `oneshot` |
| `std::sync::Mutex` guard held over `.await` | close the block before the await; or `tokio::sync::Mutex`; or an actor |
| `unbounded_channel` | `channel(n)`; the full channel slows the sender down |
| network call without a limit | `tokio::time::timeout`, plus the client's own timeout |
| `std::thread::sleep` | `tokio::time::sleep` |
| state lost when a `select!` branch loses | keep the state outside the future, see below |
| `block_on` inside async code | panics; make the caller async |
| `interval` catching up in a burst after a pause | `set_missed_tick_behavior(MissedTickBehavior::Delay)` |

## Background tasks with an owner

Every spawned task needs an answer to three questions: who sees its panic, who stops it, who waits for it?

```rust
use std::time::Duration;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

#[derive(Clone, Default)]
struct Background {
    tasks: TaskTracker,
    stop: CancellationToken,
}

impl Background {
    /// `job` gets the stop signal and ends at a point of its own choice.
    fn spawn<F>(&self, name: &'static str, job: impl FnOnce(CancellationToken) -> F)
    where
        F: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let work = tokio::spawn(job(self.stop.child_token()));
        self.tasks.spawn(async move {
            match work.await {
                Ok(Ok(())) => tracing::debug!(name, "task done"),
                Ok(Err(error)) => tracing::error!(name, %error, "task failed"),
                Err(error) => tracing::error!(name, %error, "task panicked"),
            }
        });
    }

    /// Returns false if something was still running when the time was up.
    async fn shut_down(self, patience: Duration) -> bool {
        self.stop.cancel();
        self.tasks.close();
        tokio::time::timeout(patience, self.tasks.wait()).await.is_ok()
    }
}

# #[tokio::main(flavor = "current_thread", start_paused = true)]
# async fn main() {
let background = Background::default();
let (sent, mut received) = tokio::sync::mpsc::channel(8);
background.spawn("ticker", async move |stop| {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            () = stop.cancelled() => break,
            _ = tick.tick() => sent.send("tick").await?,
        }
    }
    sent.send("saved").await?; // finish properly
    Ok(())
});
background.spawn("broken", async |_| panic!("logged, not lost"));

assert_eq!(received.recv().await, Some("tick"));
assert!(background.shut_down(Duration::from_secs(5)).await);
let mut rest = Vec::new();
while let Some(event) = received.recv().await { rest.push(event); }
assert_eq!(rest.last(), Some(&"saved"));
# }
```

In `main`: wait for the signal, stop the server, then `background.shut_down(..)`. See `web-services.md`.

## Bounded parallel work

```rust
use futures::{StreamExt, TryStreamExt, stream};

async fn fetch(id: u32) -> Result<u32, String> {
    if id == 99 { Err("gone".into()) } else { Ok(id * 2) }
}

async fn fetch_all(ids: Vec<u32>) -> Result<Vec<u32>, String> {
    stream::iter(ids)
        .map(fetch)
        .buffered(8) // at most 8 at once, results in input order. Order not needed: buffer_unordered
        .try_collect() // the first error drops, and so cancels, the rest
        .await
}

# #[tokio::main]
# async fn main() {
assert_eq!(fetch_all(vec![1, 2, 3]).await, Ok(vec![2, 4, 6]));
assert!(fetch_all(vec![1, 99]).await.is_err());

// A fixed number of different calls: one task, borrowing allowed.
let (a, b) = tokio::try_join!(fetch(1), fetch(2)).unwrap();
assert_eq!((a, b), (2, 4));
# }
```

Real parallel tasks with results: `JoinSet`. Dropping it aborts all its tasks.

```rust
use tokio::task::JoinSet;

# #[tokio::main]
# async fn main() {
let mut set = JoinSet::new();
for n in 0..4_u64 {
    set.spawn_blocking(move || (1..=n).product::<u64>()); // computing: away from the async threads
}
let mut results = Vec::new();
while let Some(finished) = set.join_next().await {
    results.push(finished.expect("the closure cannot panic"));
}
results.sort_unstable();
assert_eq!(results, [1, 1, 2, 6]);
# }
```

## select! and cancellation

`select!` drops the futures that lose. What they had read up to then is gone unless the call is cancel safe.

| Cancel safe | Not cancel safe |
|---|---|
| `mpsc::Receiver::recv`, `broadcast::recv`, `watch::changed`, `TcpListener::accept` | `read_exact`, `read_to_end`, `read_line`, `write_all` |
| `interval.tick`, `CancellationToken::cancelled`, `StreamExt::next`, `AsyncReadExt::read` | `mpsc::Sender::send(value)` (value lost; use `reserve()`), any own `async fn` with several awaits |

Keep an unsafe future alive over the rounds: create it once, pin it, pass `&mut`.

```rust
use std::{pin::pin, time::Duration};
use tokio::time::{interval, sleep};

async fn long_export() -> &'static str {
    sleep(Duration::from_millis(250)).await;
    sleep(Duration::from_millis(250)).await;
    "done"
}

# #[tokio::main(flavor = "current_thread", start_paused = true)]
# async fn main() {
let mut export = pin!(long_export()); // outside the loop
let mut heartbeat = interval(Duration::from_millis(100));
let mut beats = 0;
let result = loop {
    tokio::select! {
        result = &mut export => break result, // continues instead of starting again
        _ = heartbeat.tick() => beats += 1,
    }
};
assert_eq!(result, "done");
assert!(beats >= 5);
# }
```

Axum and hyper drop the handler when the client disconnects. Work that must finish (a payment, two writes in different systems)
belongs in a tracked task or in one database transaction.

## Shared state

| Need | Use |
|---|---|
| short access, no await inside | `std::sync::Mutex` in a small struct whose methods lock and release |
| read often, replace rarely | `RwLock<Arc<T>>`, `tokio::sync::watch`, crate `arc-swap` |
| counter, flag | `AtomicU64`, `AtomicBool` |
| compute once, async | `tokio::sync::OnceCell::get_or_try_init` |
| a resource with its own sequence (connection, file, device) | actor: one task owns it, others send messages |

```rust
use tokio::sync::{mpsc, oneshot};

enum Command {
    Add { cents: i64, reply: oneshot::Sender<i64> },
}

#[derive(Clone)]
struct Ledger(mpsc::Sender<Command>);

impl Ledger {
    fn start() -> Self {
        let (sender, mut inbox) = mpsc::channel(32); // full: callers wait
        tokio::spawn(async move {
            let mut balance = 0;
            while let Some(Command::Add { cents, reply }) = inbox.recv().await {
                balance += cents; // one owner, no lock
                let _gone = reply.send(balance); // the asker may have left
            }
        }); // ends once the last Ledger is dropped
        Self(sender)
    }

    async fn add(&self, cents: i64) -> Option<i64> {
        let (reply, answer) = oneshot::channel();
        self.0.send(Command::Add { cents, reply }).await.ok()?;
        answer.await.ok()
    }
}

# #[tokio::main]
# async fn main() {
let ledger = Ledger::start();
ledger.add(500).await;
assert_eq!(ledger.clone().add(-200).await, Some(300));
# }
```

## Future is not Send

The error comes from `tokio::spawn` or an axum handler. It names a value "used across an await".

1. `MutexGuard`, `Ref`, `Rc`: put them in a block `{ .. }` that ends before the await. `drop(guard)` is not always enough.
2. `Box<dyn Error>`: use `Box<dyn Error + Send + Sync>` or a real error type.
3. Generic trait with `async fn`: declare `-> impl Future<Output = T> + Send` in the trait.
4. Axum's "the trait `Handler` is not implemented": put `#[axum::debug_handler]` (feature `macros`) on it. Mostly the body extractor is not last.

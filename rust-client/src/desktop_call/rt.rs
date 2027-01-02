//! The timers and tasks a call runs on. The desktop uses tokio's; in the
//! browser, where tokio has neither clock nor scheduler, the same names are
//! kept by the page's own timers and event loop.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use desktop::*;
#[cfg(target_arch = "wasm32")]
pub(crate) use web::*;

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    pub(crate) use futures_util::{future::BoxFuture, stream::BoxStream};
    pub(crate) use tokio::{
        spawn,
        task::{AbortHandle, JoinSet},
        time,
    };
    pub(crate) fn boxed<T>(
        stream: impl futures_util::Stream<Item = T> + Send + 'static,
    ) -> BoxStream<'static, T> {
        Box::pin(stream)
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use futures_util::future::{AbortHandle as Abort, abortable};
    use std::{collections::BTreeMap, future::Future};
    use tokio::sync::mpsc;
    use wasm_bindgen_futures::spawn_local;

    // What the browser gives a call can't leave the page's thread.
    pub(crate) use futures_util::{
        future::LocalBoxFuture as BoxFuture, stream::LocalBoxStream as BoxStream,
    };
    pub(crate) fn boxed<T>(
        stream: impl futures_util::Stream<Item = T> + 'static,
    ) -> BoxStream<'static, T> {
        Box::pin(stream)
    }

    /// A task of its own; dropping the handle leaves it running.
    pub(crate) fn spawn(task: impl Future<Output = ()> + 'static) -> AbortHandle {
        let (task, handle) = abortable(task);
        spawn_local(async {
            let _ = task.await;
        });
        AbortHandle(handle)
    }

    /// Run `task` to its end even when this is dropped: a browser can't take
    /// back a request to open something. What nobody waits for any more is
    /// dropped as it comes, which closes it.
    pub(crate) async fn finish<T: 'static>(task: impl Future<Output = T> + 'static) -> T {
        let (done, finished) = tokio::sync::oneshot::channel();
        spawn_local(async move {
            let _ = done.send(task.await);
        });
        match finished.await {
            Ok(result) => result,
            // Only a page that's going away drops its tasks.
            Err(_) => std::future::pending().await,
        }
    }

    #[derive(Clone, Debug)]
    pub(crate) struct AbortHandle(Abort);
    impl AbortHandle {
        pub(crate) fn abort(&self) {
            self.0.abort();
        }
    }

    /// Why a task gave no result. A panic ends the whole page's program, so
    /// it can only have been aborted.
    #[derive(Debug)]
    pub(crate) struct JoinError;
    impl JoinError {
        pub(crate) fn is_cancelled(&self) -> bool {
            true
        }
    }

    /// Tasks that end with the set.
    pub(crate) struct JoinSet<T> {
        next: u64,
        live: BTreeMap<u64, Abort>,
        done: (
            mpsc::UnboundedSender<(u64, Option<T>)>,
            mpsc::UnboundedReceiver<(u64, Option<T>)>,
        ),
    }
    impl<T: 'static> JoinSet<T> {
        pub(crate) fn new() -> Self {
            Self {
                next: 0,
                live: BTreeMap::new(),
                done: mpsc::unbounded_channel(),
            }
        }
        pub(crate) fn spawn(&mut self, task: impl Future<Output = T> + 'static) -> AbortHandle {
            let (task, handle) = abortable(task);
            let id = self.next;
            self.next += 1;
            self.live.insert(id, handle.clone());
            let done = self.done.0.clone();
            spawn_local(async move {
                let _ = done.send((id, task.await.ok()));
            });
            AbortHandle(handle)
        }
        /// Whether no task's result is still to come.
        pub(crate) fn is_empty(&self) -> bool {
            self.live.is_empty()
        }
        pub(crate) async fn join_next(&mut self) -> Option<Result<T, JoinError>> {
            if self.live.is_empty() {
                return None;
            }
            let (id, result) = self.done.1.recv().await?;
            self.live.remove(&id);
            Some(result.ok_or(JoinError))
        }
        pub(crate) fn abort_all(&mut self) {
            for task in self.live.values() {
                task.abort();
            }
        }
        /// Abort every task and wait until each has let go of what it held.
        pub(crate) async fn shutdown(&mut self) {
            self.abort_all();
            while self.join_next().await.is_some() {}
        }
    }
    impl<T: 'static> Default for JoinSet<T> {
        fn default() -> Self {
            Self::new()
        }
    }
    impl<T> Drop for JoinSet<T> {
        fn drop(&mut self) {
            for task in self.live.values() {
                task.abort();
            }
        }
    }

    pub(crate) mod time {
        use std::{future::Future, time::Duration};

        pub(crate) use crate::engine::rt::{Elapsed, Instant, sleep, timeout};

        pub(crate) async fn sleep_until(at: Instant) {
            sleep(at.saturating_duration_since(Instant::now())).await;
        }
        pub(crate) async fn timeout_at<F: Future>(
            at: Instant,
            future: F,
        ) -> Result<F::Output, Elapsed> {
            timeout(at.saturating_duration_since(Instant::now()), future).await
        }

        /// What a tick that comes late does to the ones after it.
        #[derive(Clone, Copy)]
        pub(crate) enum MissedTickBehavior {
            /// Each keeps its time, and the missed ones come at once.
            Burst,
            /// The next comes a whole period later.
            Delay,
        }
        pub(crate) struct Interval {
            next: Instant,
            period: Duration,
            late: MissedTickBehavior,
        }
        /// Ticks at once, then every `period`.
        pub(crate) fn interval(period: Duration) -> Interval {
            Interval {
                next: Instant::now(),
                period,
                late: MissedTickBehavior::Burst,
            }
        }
        impl Interval {
            pub(crate) fn set_missed_tick_behavior(&mut self, late: MissedTickBehavior) {
                self.late = late;
            }
            /// Safe to drop before it's due: the tick stays.
            pub(crate) async fn tick(&mut self) {
                sleep_until(self.next).await;
                let now = Instant::now();
                self.next = match self.late {
                    MissedTickBehavior::Burst => self.next + self.period,
                    MissedTickBehavior::Delay => now + self.period,
                };
            }
            pub(crate) fn reset_immediately(&mut self) {
                self.next = Instant::now();
            }
        }
    }
}

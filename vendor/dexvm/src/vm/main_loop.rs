//! wasm: the Android main thread, as far as a single-threaded VM needs one.
//!
//! Nothing runs in the background. Delayed `Handler` tasks and WebView events
//! are dispatched from [`wait_until`], which the blocking primitives
//! (`CompletableDeferred.join`/`await`, `CountDownLatch.await`) call while the
//! thing they wait for has not happened yet.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::vm::native::kotlinx::coroutines::run_pending_jobs;
use crate::vm::native::{inv_virt, ioe, NatErr};
use crate::vm::value::JValue;
use crate::vm::Vm;

/// Synchronous host bridge for `android.webkit.WebView` operations.
pub type WebViewCall = Rc<dyn Fn(Value) -> Result<Value, String>>;

/// Longest single host `wait` when neither a task nor a deadline is pending.
const MAX_WAIT_MS: u64 = 5000;

pub(crate) struct Task {
    seq: u64,
    due_ms: u64,
    pub(crate) handler: JValue,
    pub(crate) runnable: JValue,
}

/// A WebView the host has a page for.
pub(crate) struct HostView {
    pub(crate) view: u32,
    /// The host's id, echoed back verbatim.
    pub(crate) id: Value,
    pub(crate) gone: bool,
}

#[derive(Default)]
pub struct MainLoop {
    pub(crate) tasks: Vec<Task>,
    next_seq: u64,
    /// `(token, due)` of the enclosing timeouts, outermost first.
    deadlines: Vec<(u64, u64)>,
    /// The timeout that last fired: its token and the exception thrown for it.
    expired: Option<(u64, u32)>,
    /// Whether guest code currently runs on the main thread.
    pub(crate) on_main: bool,
    pub(crate) main_looper: Option<JValue>,
    pub(crate) worker_looper: Option<JValue>,
    pub(crate) views: Vec<HostView>,
    pub(crate) events: VecDeque<(u32, Value)>,
    /// `evaluateJavascript` callbacks by call id, with the view they belong to.
    pub(crate) callbacks: HashMap<i64, (u32, JValue)>,
    last_call_id: i64,
}

impl MainLoop {
    pub(crate) fn next_call_id(&mut self) -> i64 {
        self.last_call_id += 1;
        self.last_call_id
    }

    pub(crate) fn post_delayed(&mut self, handler: JValue, runnable: JValue, delay_ms: i64) {
        self.next_seq += 1;
        self.tasks.push(Task {
            seq: self.next_seq,
            due_ms: Vm::monotonic_ms().saturating_add(delay_ms.max(0) as u64),
            handler,
            runnable,
        });
    }

    /// Whether waiting can make anything happen on the main thread.
    pub(crate) fn has_work(&self) -> bool {
        !self.tasks.is_empty() || !self.events.is_empty() || self.views.iter().any(|v| !v.gone)
    }

    /// Objects only the loop keeps alive.
    pub(crate) fn roots(&self) -> Vec<u32> {
        let values = self
            .tasks
            .iter()
            .flat_map(|t| [t.handler, t.runnable])
            .chain(self.callbacks.values().map(|(_, callback)| *callback))
            .chain(self.main_looper)
            .chain(self.worker_looper);
        values
            .filter_map(|v| match v {
                JValue::Obj(id) => Some(id),
                _ => None,
            })
            .chain(self.views.iter().map(|v| v.view))
            .collect()
    }
}

/// Runs `f` with the main-thread flag set to `on_main`, restoring it after.
pub(crate) fn on_thread<T>(vm: &mut Vm, on_main: bool, f: impl FnOnce(&mut Vm) -> T) -> T {
    let previous = std::mem::replace(&mut vm.main_loop.on_main, on_main);
    let result = f(vm);
    vm.main_loop.on_main = previous;
    result
}

/// Runs `f` with a timeout that [`wait_until`] honours. `Ok(None)` means this
/// timeout (not an enclosing one) ended `f`.
pub(crate) fn with_deadline<T>(
    vm: &mut Vm,
    timeout_ms: u64,
    f: impl FnOnce(&mut Vm) -> Result<T, NatErr>,
) -> Result<Option<T>, NatErr> {
    vm.main_loop.next_seq += 1;
    let token = vm.main_loop.next_seq;
    let depth = vm.main_loop.deadlines.len();
    let due = Vm::monotonic_ms().saturating_add(timeout_ms);
    vm.main_loop.deadlines.push((token, due));
    let result = f(vm);
    vm.main_loop.deadlines.truncate(depth);
    match result {
        Err(NatErr::Throw(id)) if vm.main_loop.expired == Some((token, id)) => Ok(None),
        other => other.map(Some),
    }
}

/// Pumps the main thread until `done`. Returns false when nothing is left that
/// could still make it true. An enclosing timeout that passes throws
/// `TimeoutCancellationException`.
pub(crate) fn wait_until(
    vm: &mut Vm,
    done: impl Fn(&Vm) -> bool,
) -> Result<bool, NatErr> {
    loop {
        if done(vm) {
            return Ok(true);
        }
        let now = Vm::monotonic_ms();
        let deadline = vm.main_loop.deadlines.iter().copied().min_by_key(|d| d.1);
        if let Some((token, due)) = deadline.filter(|d| d.1 <= now) {
            let error = vm.throwable_of(
                "Lkotlinx/coroutines/TimeoutCancellationException;",
                format!("Timed out waiting ({} ms late)", now - due),
            );
            vm.main_loop.expired = Some((token, error));
            return Err(NatErr::Throw(error));
        }
        let next = (0..vm.main_loop.tasks.len()).min_by_key(|&i| {
            let task = &vm.main_loop.tasks[i];
            (task.due_ms, task.seq)
        });
        if let Some(i) = next.filter(|&i| vm.main_loop.tasks[i].due_ms <= now) {
            let task = vm.main_loop.tasks.remove(i);
            on_thread(vm, true, |vm| inv_virt(vm, task.runnable, "run", "()V", &[]))?;
            continue;
        }
        if let Some((view, event)) = vm.main_loop.events.pop_front() {
            #[cfg(feature = "android")]
            crate::vm::native::android::webview::dispatch_event(vm, view, &event)?;
            #[cfg(not(feature = "android"))]
            let _ = (view, event);
            continue;
        }

        let wake = next
            .map(|i| vm.main_loop.tasks[i].due_ms)
            .into_iter()
            .chain(deadline.map(|d| d.1))
            .min();
        let left = wake.map(|at| at - now);
        if vm.main_loop.views.iter().any(|v| !v.gone) {
            poll_views(vm, left.unwrap_or(MAX_WAIT_MS).min(MAX_WAIT_MS))?;
            continue;
        }
        if next.is_none() {
            // The last thing that could complete it: a detached coroutine.
            let (ran, _, next_job) = run_pending_jobs(vm, Some(1));
            if ran > 0 {
                continue;
            }
            let Some(job) = next_job else {
                return Ok(false);
            };
            std::thread::sleep(Duration::from_millis(left.map_or(job, |l| l.min(job))));
            continue;
        }
        std::thread::sleep(Duration::from_millis(left.unwrap_or(0)));
    }
}

fn poll_views(vm: &mut Vm, timeout_ms: u64) -> Result<(), NatErr> {
    let live: Vec<(u32, Value)> = vm
        .main_loop
        .views
        .iter()
        .filter(|v| !v.gone)
        .map(|v| (v.view, v.id.clone()))
        .collect();
    let last = live.len() - 1;
    for (i, (view, id)) in live.into_iter().enumerate() {
        // Only the last view may block, and only when the others were quiet.
        let timeout = if i == last && vm.main_loop.events.is_empty() {
            timeout_ms
        } else {
            0
        };
        let mut reply = host_call(vm, json!({"op": "wait", "id": id, "timeoutMs": timeout}))?;
        if let Some(Value::Array(events)) = reply.get_mut("events").map(Value::take) {
            vm.main_loop
                .events
                .extend(events.into_iter().map(|event| (view, event)));
        }
    }
    Ok(())
}

/// One host WebView operation; a host failure becomes an `IOException`.
pub(crate) fn host_call(vm: &mut Vm, request: Value) -> Result<Value, NatErr> {
    let op = request["op"].as_str().unwrap_or_default().to_string();
    let result = match vm.webview.clone() {
        Some(call) => call(request),
        None => Err("not provided by the host".to_string()),
    };
    result.map_err(|e| ioe(vm, format!("WebView {op} failed: {e}")))
}

impl Vm {
    /// Ends the main thread's work for one top-level operation: closes every
    /// page the guest left open and drops what was still queued.
    pub fn finish_main_loop(&mut self) {
        for view in std::mem::take(&mut self.main_loop.views) {
            if host_call(self, json!({"op": "destroy", "id": view.id})).is_err() {
                log::warn!("dexvm: the host failed to destroy a leftover WebView");
            }
        }
        self.main_loop.tasks.clear();
        self.main_loop.events.clear();
        self.main_loop.callbacks.clear();
        self.main_loop.deadlines.clear();
        self.main_loop.expired = None;
        self.main_loop.on_main = false;
    }
}

#[cfg(all(test, feature = "android"))]
mod tests {
    use super::*;
    use crate::vm::native::{payload, Native};
    use crate::vm::NativeEntry;

    const RUN: &str = "Ltest/CountDown;";

    fn count_down(vm: &mut Vm, args: &[JValue]) -> Result<JValue, NatErr> {
        let latch = vm.arena.objects[args[0].as_obj() as usize].native.clone();
        if let Some(Native::Lazy(latch)) = latch {
            inv_virt(vm, latch, "countDown", "()V", &[])?;
        }
        Ok(JValue::Null)
    }

    /// A VM, a latch of 1, a Handler, and a Runnable that counts it down.
    fn setup() -> (Vm, JValue, JValue, JValue) {
        let mut vm = Vm::new(Vec::new(), Box::new(Vec::new())).unwrap();
        vm.register_native(NativeEntry {
            class: RUN,
            name: "run",
            sig: "()V",
            instance: true,
            f: count_down,
        })
        .unwrap();
        let mut object = |desc: &str, native| {
            let class = vm.ensure_class_by_desc(desc).unwrap();
            let id = vm.alloc_instance(class).unwrap();
            vm.arena.objects[id as usize].native = Some(native);
            JValue::Obj(id)
        };
        let latch = object(
            "Ljava/util/concurrent/CountDownLatch;",
            Native::CountDownLatch(1),
        );
        let handler = object("Landroid/os/Handler;", Native::Opaque);
        let runnable = object(RUN, Native::Lazy(latch));
        (vm, latch, handler, runnable)
    }

    fn is_open(vm: &Vm, latch: JValue) -> bool {
        matches!(payload(vm, latch), Some(Native::CountDownLatch(0)))
    }

    #[test]
    fn delayed_tasks_run_only_when_due() {
        let (mut vm, latch, handler, runnable) = setup();
        let start = Vm::monotonic_ms();
        vm.main_loop.post_delayed(handler, runnable, 60);
        assert!(!is_open(&vm, latch));
        assert!(wait_until(&mut vm, |vm| is_open(vm, latch)).unwrap());
        assert!(Vm::monotonic_ms() - start >= 60);
    }

    #[test]
    fn removed_callbacks_never_run_and_an_idle_loop_gives_up() {
        let (mut vm, latch, handler, runnable) = setup();
        vm.main_loop.post_delayed(handler, runnable, 0);
        vm.invoke_virtual_args(
            handler,
            "removeCallbacks",
            "(Ljava/lang/Runnable;)V",
            vec![runnable],
        )
        .unwrap();
        assert!(!wait_until(&mut vm, |vm| is_open(vm, latch)).unwrap());
    }

    #[test]
    fn only_the_timeout_that_fired_is_swallowed() {
        let (mut vm, latch, handler, runnable) = setup();
        vm.main_loop.post_delayed(handler, runnable, 10_000);
        // The outer timeout passes first: the inner one must let it through.
        let mut inner_returned = false;
        let outer = with_deadline(&mut vm, 20, |vm| {
            let inner = with_deadline(vm, 5_000, |vm| wait_until(vm, |vm| is_open(vm, latch)));
            inner_returned = inner.is_ok();
            inner
        });
        assert!(matches!(outer, Ok(None)));
        assert!(!inner_returned);
        assert!(vm.main_loop.deadlines.is_empty());
    }

    #[test]
    fn queued_tasks_survive_gc() {
        let (mut vm, latch, handler, runnable) = setup();
        vm.main_loop.post_delayed(handler, runnable, 0);
        vm.gc(&[]);
        assert!(wait_until(&mut vm, |vm| is_open(vm, latch)).unwrap());
    }
}

//! kotlinx.coroutines host shims.

use crate::vm::main_loop::{on_thread, wait_until, with_deadline};
use crate::vm::native::*;

pub(crate) fn coroutine_scope_create(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lkotlinx/coroutines/CoroutineScope;", Native::Opaque)
}
pub(crate) fn coroutines_global_scope(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lkotlinx/coroutines/GlobalScope;", Native::Opaque)
}
pub(crate) fn coroutines_dispatchers_io(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/CoroutineDispatcher;",
        Native::Opaque,
    )
}
pub(crate) fn coroutines_dispatchers_main(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/MainCoroutineDispatcher;",
        Native::Opaque,
    )
}
pub(crate) fn coroutines_run_blocking(vm: &mut Vm, args: &[JValue]) -> R {
    inv_virt(
        vm,
        args[1],
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[JValue::Null, JValue::Null],
    )
}
/// wasm: `withTimeout(Duration)`. Waits inside the block (`join`, `await`) end
/// when the timeout passes; other code is not interrupted, so the elapsed time
/// is also checked after the block returns.
pub(crate) fn coroutines_with_timeout(vm: &mut Vm, args: &[JValue]) -> R {
    let timeout_ms = long_of(vm, args[0]);
    let start = Vm::monotonic_ms();
    let block = |vm: &mut Vm| {
        inv_virt(
            vm,
            args[1],
            "invoke",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[JValue::Null, args[2]],
        )
    };
    if timeout_ms <= 0 {
        return block(vm);
    }
    let result = with_deadline(vm, timeout_ms as u64, block);
    if matches!(result, Ok(None)) || Vm::monotonic_ms().saturating_sub(start) > timeout_ms as u64 {
        let error = vm.throwable_of(
            "Lkotlinx/coroutines/TimeoutCancellationException;",
            format!("Timed out waiting for {timeout_ms} ms"),
        );
        return Err(NatErr::Throw(error));
    }
    result.map(|value| value.unwrap_or(JValue::Null))
}
/// wasm: `withTimeoutOrNull(Duration)`. A non-positive timeout yields null
/// immediately; a positive one yields null when it ends a wait inside the
/// block, or when the block took longer than that. The block's own exceptions
/// propagate otherwise.
pub(crate) fn coroutines_with_timeout_or_null(vm: &mut Vm, args: &[JValue]) -> R {
    let timeout_ms = long_of(vm, args[0]);
    if timeout_ms <= 0 {
        return Ok(JValue::Null);
    }
    let start = Vm::monotonic_ms();
    let result = with_deadline(vm, timeout_ms as u64, |vm| coroutines_scope(vm, &args[1..]));
    if Vm::monotonic_ms().saturating_sub(start) > timeout_ms as u64 {
        return Ok(JValue::Null);
    }
    result.map(|value| value.unwrap_or(JValue::Null))
}
pub(crate) fn completable_deferred_default(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/CompletableDeferred;",
        Native::Deferred {
            value: JValue::Null,
            error: JValue::Null,
            completed: false,
        },
    )
}

/// wasm: `CompletableDeferred(value)` overload (completed immediately).
pub(crate) fn completable_deferred_value(vm: &mut Vm, args: &[JValue]) -> R {
    alloc(
        vm,
        "Lkotlinx/coroutines/CompletableDeferred;",
        Native::Deferred {
            value: args[0],
            error: JValue::Null,
            completed: true,
        },
    )
}
pub(crate) fn semaphore_default(vm: &mut Vm, args: &[JValue]) -> R {
    let permits = int_of(vm, args[0]);
    let mask = int_of(vm, args[2]);
    let acquired = if mask & 2 != 0 { 0 } else { int_of(vm, args[1]) };
    if permits < 0 || acquired < 0 || acquired > permits {
        return Err(iae(vm, "Semaphore permits must be non-negative and acquired <= permits"));
    }
    alloc(
        vm,
        "Lkotlinx/coroutines/sync/Semaphore;",
        Native::KotlinxSemaphore {
            permits: permits - acquired,
            max: permits,
        },
    )
}
pub(crate) fn semaphore_acquire(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::KotlinxSemaphore { permits, .. }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    if *permits > 0 {
        *permits -= 1;
    }
    Ok(JValue::Null)
}
pub(crate) fn semaphore_release(vm: &mut Vm, args: &[JValue]) -> R {
    let count = if args.len() > 1 { int_of(vm, args[1]) } else { 1 };
    if count < 0 {
        return Err(iae(vm, "Semaphore release count must be non-negative"));
    }
    let Some(Native::KotlinxSemaphore { permits, max }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *permits = (*permits).saturating_add(count).min(*max);
    Ok(JValue::Null)
}
pub(crate) fn semaphore_available(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::KotlinxSemaphore { permits, .. }) => Ok(JValue::Int(*permits)),
        _ => Err(npe(vm)),
    }
}
pub(crate) fn mutex_default(vm: &mut Vm, args: &[JValue]) -> R {
    // `Mutex$default(Z, I, Object)`: bit 0 of the mask means `locked` is
    // defaulted to false; otherwise honour the passed initial state.
    let locked = if args.len() > 1 && (int_of(vm, args[1]) & 1) != 0 {
        false
    } else if args.is_empty() {
        false
    } else {
        int_of(vm, args[0]) != 0
    };
    alloc(
        vm,
        "Lkotlinx/coroutines/sync/Mutex;",
        Native::Mutex { locked },
    )
}
/// wasm: `lock` is wait-free (always succeeds) because coroutines run
/// synchronously on a single thread; the optional `owner` argument is ignored
/// and not tracked, matching the existing cooperative shim.
pub(crate) fn mutex_lock(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Mutex { locked }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    *locked = true;
    Ok(JValue::Null)
}
pub(crate) fn mutex_try_lock(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Mutex { locked }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    if *locked {
        return Ok(JValue::Int(0));
    }
    *locked = true;
    Ok(JValue::Int(1))
}
/// wasm: `unlock` on an unlocked mutex throws IllegalStateException, as
/// kotlinx.coroutines does (the optional `owner` argument is ignored).
pub(crate) fn mutex_unlock(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(Native::Mutex { locked }) = payload_mut(vm, args[0]) else {
        return Err(npe(vm));
    };
    if !*locked {
        return Err(NatErr::Throw(vm.err_ise("Mutex is not locked")));
    }
    *locked = false;
    Ok(JValue::Null)
}
pub(crate) fn mutex_is_locked(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Mutex { locked }) => Ok(JValue::Int(i32::from(*locked))),
        _ => Err(npe(vm)),
    }
}
// wasm: run one step of a PendingJob; returns Ok(true) if suspended again, Ok(false) if completed.
fn execute_pending_step(vm: &mut Vm, job: &mut crate::vm::PendingJob, allow_suspend: bool) -> Result<bool, crate::vm::error::JvmError> {
    let prev_running = vm.running_pending_job;
    let prev_suspend = vm.pending_suspend.take();
    vm.running_pending_job = allow_suspend;

    let res = match job.continuation {
        None => vm.invoke_virtual_args(
            job.block,
            "invoke",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            vec![job.scope, JValue::Null],
        ),
        Some(cont) => resume_continuation_chain(vm, cont),
    };

    let susp = vm.pending_suspend.take();
    vm.running_pending_job = prev_running;
    vm.pending_suspend = prev_suspend;

    match res {
        Ok(val) if allow_suspend && vm.is_coroutine_suspended(val) => {
            if let Some((next_cont, due_at_ms)) = susp {
                job.continuation = Some(next_cont);
                job.due_at_ms = due_at_ms;
                Ok(true)
            } else {
                Ok(false)
            }
        }
        Ok(_) => Ok(false),
        Err(e) => Err(e),
    }
}

pub(crate) fn resume_continuation_chain(
    vm: &mut Vm,
    start: JValue,
) -> Result<JValue, crate::vm::error::JvmError> {
    let mut cur = start;
    let mut param = lazy_unit_instance(vm);
    loop {
        let result = vm.invoke_virtual_args(
            cur,
            "invokeSuspend",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            vec![param],
        );
        if matches!(&result, Ok(value) if vm.is_coroutine_suspended(*value)) {
            return result;
        }
        let parent = match cur {
            JValue::Obj(id) => vm.continuation_completions.get(&id).copied(),
            _ => None,
        };
        match parent {
            Some(parent) if vm.is_dex_continuation(parent) => {
                cur = parent;
                param = match result {
                    Ok(value) => value,
                    Err(JvmError::Uncaught(error)) => {
                        let failure = Native::ResultFailure(JValue::Obj(error));
                        alloc(vm, "Lkotlin/Result$Failure;", failure)?
                    }
                    Err(e) => return Err(e),
                };
            }
            _ => return result,
        }
    }
}

fn format_jvm_error(vm: &Vm, e: &crate::vm::error::JvmError) -> String {
    match e {
        crate::vm::error::JvmError::Uncaught(id) => {
            let class = vm
                .arena
                .objects
                .get(*id as usize)
                .map(|o| vm.class_desc_str(o.class))
                .unwrap_or_default();
            let msg = vm
                .payload_of(JValue::Obj(*id))
                .and_then(|p| match p {
                    Native::Throwable { message, .. } => message.clone(),
                    _ => None,
                })
                .unwrap_or_default();
            format!("uncaught {class}: {msg}")
        }
        other => other.to_string(),
    }
}

/// Runs currently-due pending detached coroutine jobs in this VM instance.
/// Returns `(ran, remaining, next_due_ms)`.
// wasm:
pub fn run_pending_jobs(vm: &mut Vm, max_jobs: Option<usize>) -> (usize, usize, Option<u64>) {
    let limit = max_jobs.unwrap_or(usize::MAX).max(1);
    let mut ran = 0usize;

    while ran < limit {
        let now_ms = Vm::monotonic_ms();
        let Some(pos) = vm.pending_jobs.iter().position(|j| j.due_at_ms <= now_ms) else {
            break;
        };
        let mut job = vm.pending_jobs.remove(pos);
        let job_id = job.job_obj;
        vm.job_states.insert(job_id, crate::vm::JobState::Running);
        ran += 1;

        match execute_pending_step(vm, &mut job, true) {
            Ok(true) => {
                // Suspended again via delay(); re-queue unless cancelled during step.
                if vm.job_states.get(&job_id) != Some(&crate::vm::JobState::Cancelled) {
                    vm.job_states.insert(job_id, crate::vm::JobState::Pending);
                    vm.pending_jobs.push(job);
                }
            }
            Ok(false) => {
                if vm.job_states.get(&job_id) != Some(&crate::vm::JobState::Cancelled) {
                    vm.job_states.insert(job_id, crate::vm::JobState::Completed);
                }
            }
            Err(e) => {
                let desc = format_jvm_error(vm, &e);
                log::warn!("dexvm pending job failed: {desc}");
                vm.job_states.insert(job_id, crate::vm::JobState::Completed);
            }
        }
    }

    let now_ms = Vm::monotonic_ms();
    let remaining = vm.pending_jobs.len();
    let next_due_ms = vm
        .pending_jobs
        .iter()
        .map(|j| j.due_at_ms.saturating_sub(now_ms))
        .min();
    (ran, remaining, next_due_ms)
}

/// Runs currently-due detached jobs that were enqueued at or after `start_idx`
/// without touching earlier unrelated jobs. Returns `(ran, all_succeeded)`.
// wasm: used by KeiSource filter fetching to synchronously complete the
// background `fetchFilterData()` job spawned by `getFilterList()`.
pub fn run_pending_jobs_from(vm: &mut Vm, start_idx: usize) -> (usize, bool) {
    let mut ran = 0usize;
    let mut all_ok = true;
    let mut deferred = Vec::new();

    while vm.pending_jobs.len() > start_idx {
        let now_ms = Vm::monotonic_ms();
        let Some(rel_pos) = vm.pending_jobs[start_idx..]
            .iter()
            .position(|j| j.due_at_ms <= now_ms)
        else {
            break;
        };
        let pos = start_idx + rel_pos;
        let mut job = vm.pending_jobs.remove(pos);
        let job_id = job.job_obj;
        vm.job_states.insert(job_id, crate::vm::JobState::Running);
        ran += 1;

        match execute_pending_step(vm, &mut job, true) {
            Ok(true) => {
                // Suspended via delay(); re-queue for later without blocking here.
                if vm.job_states.get(&job_id) != Some(&crate::vm::JobState::Cancelled) {
                    vm.job_states.insert(job_id, crate::vm::JobState::Pending);
                    deferred.push(job);
                }
            }
            Ok(false) => {
                if vm.job_states.get(&job_id) != Some(&crate::vm::JobState::Cancelled) {
                    vm.job_states.insert(job_id, crate::vm::JobState::Completed);
                }
            }
            Err(e) => {
                all_ok = false;
                let desc = format_jvm_error(vm, &e);
                log::warn!("dexvm pending job failed: {desc}");
                vm.job_states.insert(job_id, crate::vm::JobState::Completed);
            }
        }
    }

    vm.pending_jobs.extend(deferred);
    (ran, all_ok)
}

pub(crate) fn coroutines_launch_default(vm: &mut Vm, args: &[JValue]) -> R {
    // wasm: structured concurrency scopes (`coroutineScope { launch {} }`,
    // `supervisorScope`, `withContext`) run inline; detached launches
    // (`GlobalScope.launch`, `CoroutineScope(...).launch`) are enqueued to
    // `vm.pending_jobs` and executed later via `runPending` (or inline on `join()`).
    let is_structured = match args.first() {
        Some(JValue::Obj(id)) => vm.structured_scopes.contains(id),
        _ => false,
    };
    let job = alloc(vm, "Lkotlinx/coroutines/Job;", Native::Opaque)?;
    let job_id = job.as_obj();
    if is_structured {
        vm.job_states.insert(job_id, crate::vm::JobState::Running);
        let scope = args[0];
        match vm.invoke_virtual_args(
            args[3],
            "invoke",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            vec![scope, JValue::Null],
        ) {
            Ok(_) => {}
            // Structured child failures are collected on the scope and
            // rethrown by coroutineScope/withContext at scope exit.
            Err(JvmError::Uncaught(error_id)) => {
                record_scope_failure(vm, scope, JValue::Obj(error_id));
            }
            Err(e) => {
                vm.job_states.insert(job_id, crate::vm::JobState::Completed);
                return Err(NatErr::Fatal(e));
            }
        }
        vm.job_states.insert(job_id, crate::vm::JobState::Completed);
    } else {
        vm.job_states.insert(job_id, crate::vm::JobState::Pending);
        vm.pending_jobs.push(crate::vm::PendingJob {
            job_obj: job_id,
            scope: args[0],
            block: args[3],
            continuation: None,
            due_at_ms: 0,
        });
    }
    Ok(job)
}
/// `CoroutineContext + CoroutineContext`. Only the dispatcher of a context
/// matters here, so that is what the sum keeps.
fn context_plus(vm: &mut Vm, args: &[JValue]) -> R {
    let is_dispatcher = vm
        .object_class(args[1])
        .is_some_and(|class| vm.class_desc_str(class).ends_with("CoroutineDispatcher"));
    Ok(if is_dispatcher { args[1] } else { args[0] })
}

/// wasm: `CoroutineStart` constants.
pub(crate) fn lazy_coroutine_start(vm: &mut Vm) -> JValue {
    alloc(vm, "Lkotlinx/coroutines/CoroutineStart;", Native::Opaque).unwrap_or(JValue::Null)
}

/// `delay(millis, continuation)` / `delay-VtjQ1oo(durationMs, continuation)`.
// wasm: inside `runPending`, suspend truly by returning COROUTINE_SUSPENDED and
// recording the continuation + due timestamp; elsewhere sleep via WASI poll_oneoff.
pub(crate) fn coroutines_delay(vm: &mut Vm, args: &[JValue]) -> R {
    let millis = long_of(vm, args[0]);
    if millis > 0 {
        if vm.running_pending_job && args.len() > 1 && !args[1].is_null_ref() {
            let due_at_ms = Vm::monotonic_ms().saturating_add(millis as u64);
            vm.pending_suspend = Some((args[1], due_at_ms));
            return Ok(vm.coroutine_suspended_token());
        }
        std::thread::sleep(std::time::Duration::from_millis(millis as u64));
    }
    Ok(lazy_unit_instance(vm))
}

pub(crate) fn job_is_active(vm: &mut Vm, args: &[JValue]) -> R {
    let active = match args.first() {
        Some(JValue::Obj(id)) => matches!(
            vm.job_states.get(id),
            Some(crate::vm::JobState::Pending | crate::vm::JobState::Running) | None
        ),
        _ => false,
    };
    Ok(JValue::Int(i32::from(active)))
}

pub(crate) fn job_is_completed(vm: &mut Vm, args: &[JValue]) -> R {
    let completed = match args.first() {
        Some(JValue::Obj(id)) => matches!(
            vm.job_states.get(id),
            Some(crate::vm::JobState::Completed | crate::vm::JobState::Cancelled)
        ),
        _ => false,
    };
    Ok(JValue::Int(i32::from(completed)))
}

pub(crate) fn job_is_cancelled(vm: &mut Vm, args: &[JValue]) -> R {
    let cancelled = match args.first() {
        Some(JValue::Obj(id)) => {
            matches!(vm.job_states.get(id), Some(crate::vm::JobState::Cancelled))
        }
        _ => false,
    };
    Ok(JValue::Int(i32::from(cancelled)))
}

pub(crate) fn job_join(vm: &mut Vm, args: &[JValue]) -> R {
    let Some(JValue::Obj(job_id)) = args.first().copied() else {
        return Ok(lazy_unit_instance(vm));
    };
    if let Some(pos) = vm.pending_jobs.iter().position(|j| j.job_obj == job_id) {
        let mut job = vm.pending_jobs.remove(pos);
        vm.job_states.insert(job_id, crate::vm::JobState::Running);
        if let Err(e) = execute_pending_step(vm, &mut job, false) {
            let desc = format_jvm_error(vm, &e);
            log::warn!("dexvm joined job failed: {desc}");
        }
        if vm.job_states.get(&job_id) != Some(&crate::vm::JobState::Cancelled) {
            vm.job_states.insert(job_id, crate::vm::JobState::Completed);
        }
    }
    Ok(lazy_unit_instance(vm))
}

pub(crate) fn coroutines_supervisor_job_default(vm: &mut Vm, _args: &[JValue]) -> R {
    alloc(vm, "Lkotlinx/coroutines/CompletableJob;", Native::Opaque)
}
pub(crate) fn coroutines_job_cancel_default(vm: &mut Vm, args: &[JValue]) -> R {
    if let Some(JValue::Obj(id)) = args.first().copied() {
        vm.job_states.insert(id, crate::vm::JobState::Cancelled);
        vm.pending_jobs.retain(|j| j.job_obj != id);
    }
    Ok(JValue::Null)
}
pub(crate) fn coroutines_is_active(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(1))
}
pub(crate) fn coroutines_get_immediate(_vm: &mut Vm, args: &[JValue]) -> R {
    Ok(args[0])
}
/// A structured scope stores `[first_child_failure, supervisor_flag]` in a
/// Native::List payload so launch can record the first child failure and the
/// scope-exit helper can decide whether to rethrow it.
fn alloc_scope(vm: &mut Vm, supervisor: bool) -> R {
    let scope = alloc(
        vm,
        "Lkotlinx/coroutines/CoroutineScope;",
        Native::List(vec![JValue::Null, JValue::Int(i32::from(supervisor))]),
    )?;
    vm.structured_scopes.insert(scope.as_obj());
    Ok(scope)
}

fn record_scope_failure(vm: &mut Vm, scope: JValue, error: JValue) {
    if let Some(Native::List(slot)) = payload_mut(vm, scope) {
        if !slot.is_empty() && slot[0].is_null_ref() {
            slot[0] = error;
        }
    }
}

fn scope_failure(vm: &Vm, scope: JValue) -> JValue {
    match payload(vm, scope) {
        Some(Native::List(slot)) => slot.first().copied().unwrap_or(JValue::Null),
        _ => JValue::Null,
    }
}

fn run_structured_scope(vm: &mut Vm, block: JValue, cont: JValue, supervisor: bool) -> R {
    let scope = alloc_scope(vm, supervisor)?;
    let result = inv_virt(
        vm,
        block,
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[scope, cont],
    );
    let failure = scope_failure(vm, scope);
    match result {
        Ok(value) => {
            if let JValue::Obj(error_id) = failure {
                if supervisor {
                    let desc =
                        format_jvm_error(vm, &JvmError::Uncaught(error_id));
                    log::warn!("dexvm supervisorScope swallowed child failure: {desc}");
                    Ok(value)
                } else {
                    Err(NatErr::Throw(error_id))
                }
            } else {
                Ok(value)
            }
        }
        Err(e) => Err(e),
    }
}

pub(crate) fn coroutines_supervisor_scope(vm: &mut Vm, args: &[JValue]) -> R {
    run_structured_scope(vm, args[0], args[1], true)
}
pub(crate) fn coroutines_scope(vm: &mut Vm, args: &[JValue]) -> R {
    run_structured_scope(vm, args[0], args[1], false)
}
pub(crate) fn coroutines_with_context(vm: &mut Vm, args: &[JValue]) -> R {
    let on_main = match vm.object_class(args[0]).map(|c| vm.class_desc_str(c)) {
        Some(class) if class == "kotlinx.coroutines.MainCoroutineDispatcher" => true,
        Some(class) if class == "kotlinx.coroutines.CoroutineDispatcher" => false,
        _ => vm.main_loop.on_main,
    };
    on_thread(vm, on_main, |vm| {
        run_structured_scope(vm, args[1], args[2], false)
    })
}
pub(crate) fn coroutines_async_default(vm: &mut Vm, args: &[JValue]) -> R {
    // Run the body eagerly (extensions rely on immediate execution), but
    // capture a thrown Java exception into the Deferred; `await()` rethrows it.
    let (value, error) = match inv_virt(
        vm,
        args[3],
        "invoke",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[args[0], JValue::Null],
    ) {
        Ok(value) => (value, JValue::Null),
        Err(NatErr::Throw(id)) => (JValue::Null, JValue::Obj(id)),
        Err(e) => return Err(e),
    };
    alloc(
        vm,
        "Lkotlinx/coroutines/Deferred;",
        Native::Deferred {
            value,
            error,
            completed: true,
        },
    )
}
/// Pumps the main thread until the deferred is completed.
fn wait_for_deferred(vm: &mut Vm, deferred: JValue) -> Result<(), NatErr> {
    let completed = wait_until(vm, |vm| {
        !matches!(
            payload(vm, deferred),
            Some(Native::Deferred {
                completed: false,
                ..
            })
        )
    })?;
    if completed {
        Ok(())
    } else {
        Err(NatErr::Throw(vm.err_ise(
            "Deferred was never completed and nothing is left that could complete it",
        )))
    }
}

pub(crate) fn deferred_await(vm: &mut Vm, args: &[JValue]) -> R {
    wait_for_deferred(vm, args[0])?;
    match payload(vm, args[0]) {
        Some(Native::Deferred { value, error, .. }) => {
            if let JValue::Obj(id) = *error {
                Err(NatErr::Throw(id))
            } else {
                Ok(*value)
            }
        }
        _ => Err(npe(vm)),
    }
}

/// wasm: `CompletableDeferred.complete(value)` / `completeExceptionally` —
/// the VM has no scheduler, so completion is just storing the result. A
/// deferred can only be completed once; later calls return false.
pub(crate) fn deferred_complete(vm: &mut Vm, args: &[JValue]) -> R {
    let value = args[1];
    let Some(Native::Deferred {
        value: slot,
        error,
        completed,
    }) = payload_mut(vm, args[0])
    else {
        return Err(npe(vm));
    };
    if *completed {
        return Ok(JValue::Int(0));
    }
    *slot = value;
    *error = JValue::Null;
    *completed = true;
    Ok(JValue::Int(1))
}

pub(crate) fn deferred_complete_exceptionally(vm: &mut Vm, args: &[JValue]) -> R {
    let error = args[1];
    if error.is_null_ref() {
        return Err(npe(vm));
    }
    let Some(Native::Deferred {
        value,
        error: slot,
        completed,
    }) = payload_mut(vm, args[0])
    else {
        return Err(npe(vm));
    };
    if *completed {
        return Ok(JValue::Int(0));
    }
    *value = JValue::Null;
    *slot = error;
    *completed = true;
    Ok(JValue::Int(1))
}

/// wasm: `CompletableDeferred.join`: like `await`, without reporting the
/// stored error.
pub(crate) fn deferred_join(vm: &mut Vm, args: &[JValue]) -> R {
    wait_for_deferred(vm, args[0])?;
    Ok(lazy_unit_instance(vm))
}

// wasm: `suspendCancellableCoroutine` support. `Call.enqueue` runs its callback
// before returning, so the result is already stored when `getResult` is called
// and the coroutine never really suspends.
pub(crate) fn cancellable_continuation_init(vm: &mut Vm, args: &[JValue]) -> R {
    vm.arena.objects[args[0].as_obj() as usize].native =
        Some(Native::CancellableContinuation(None));
    Ok(JValue::Null)
}

fn cancellable_continuation_complete(
    vm: &mut Vm,
    continuation: JValue,
    result: Result<JValue, JValue>,
) -> R {
    match payload_mut(vm, continuation) {
        Some(Native::CancellableContinuation(state @ None)) => {
            *state = Some(result);
            Ok(JValue::Null)
        }
        Some(Native::CancellableContinuation(Some(_))) => {
            Err(NatErr::Throw(vm.err_ise("CancellableContinuation already resumed")))
        }
        _ => Err(npe(vm)),
    }
}

/// `resume(value, onCancellation)`: never cancelled, so the callback is unused.
pub(crate) fn cancellable_continuation_resume(vm: &mut Vm, args: &[JValue]) -> R {
    cancellable_continuation_complete(vm, args[0], Ok(args[1]))
}

/// `resumeWith(Result)`: the inline class arrives unboxed, as either the value
/// itself or a `Result.Failure`.
pub(crate) fn cancellable_continuation_resume_with(vm: &mut Vm, args: &[JValue]) -> R {
    let result = match payload(vm, args[1]) {
        Some(Native::ResultFailure(error)) => Err(*error),
        _ => Ok(args[1]),
    };
    cancellable_continuation_complete(vm, args[0], result)
}

pub(crate) fn cancellable_continuation_get_result(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::CancellableContinuation(Some(Ok(value)))) => Ok(*value),
        Some(Native::CancellableContinuation(Some(Err(error)))) => {
            Err(NatErr::Throw(error.as_obj()))
        }
        // Returning COROUTINE_SUSPENDED would leak the token to a top-level
        // caller that never resumes it.
        Some(Native::CancellableContinuation(None)) => Err(NatErr::Throw(vm.err_ise(
            "suspendCancellableCoroutine was not resumed synchronously; asynchronous resume is not supported",
        ))),
        _ => Err(npe(vm)),
    }
}

pub(crate) fn cancellable_continuation_noop(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Null)
}

pub(crate) fn cancellable_continuation_is_cancelled(_vm: &mut Vm, _args: &[JValue]) -> R {
    Ok(JValue::Int(0))
}

pub(crate) fn deferred_is_completed(vm: &mut Vm, args: &[JValue]) -> R {
    match payload(vm, args[0]) {
        Some(Native::Deferred { completed, .. }) => {
            Ok(JValue::Int(i32::from(*completed)))
        }
        _ => Err(npe(vm)),
    }
}
pub(crate) fn deferred_await_all(vm: &mut Vm, args: &[JValue]) -> R {
    let values = coll_elems(vm, args[0])?
        .into_iter()
        .map(|v| deferred_await(vm, &[v]))
        .collect::<Result<Vec<_>, _>>()?;
    list_alloc(vm, values)
}

/// `awaitAll(vararg deferreds)`.
fn deferred_await_all_vararg(vm: &mut Vm, args: &[JValue]) -> R {
    let deferreds = match payload(vm, args[0]) {
        Some(Native::Array(ArrayData::Obj(items))) => items.clone(),
        _ => return Err(npe(vm)),
    };
    let values = deferreds
        .into_iter()
        .map(|v| deferred_await(vm, &[v]))
        .collect::<Result<Vec<_>, _>>()?;
    list_alloc(vm, values)
}

pub(crate) const TABLE: &[NativeEntry] = &[
    ne!("Lkotlinx/coroutines/CoroutineScopeKt;", "CoroutineScope", "(Lkotlin/coroutines/CoroutineContext;)Lkotlinx/coroutines/CoroutineScope;", false, coroutine_scope_create),
    ne!("Lkotlinx/coroutines/GlobalScope;", "getInstance", "()Lkotlinx/coroutines/GlobalScope;", false, coroutines_global_scope),
    ne!("Lkotlinx/coroutines/Dispatchers;", "getIO", "()Lkotlinx/coroutines/CoroutineDispatcher;", false, coroutines_dispatchers_io),
    ne!("Lkotlin/coroutines/CoroutineContext;", "plus", "(Lkotlin/coroutines/CoroutineContext;)Lkotlin/coroutines/CoroutineContext;", true, context_plus),
    ne!("Lkotlinx/coroutines/Dispatchers;", "getDefault", "()Lkotlinx/coroutines/CoroutineDispatcher;", false, coroutines_dispatchers_io),
    ne!("Lkotlinx/coroutines/Dispatchers;", "getUnconfined", "()Lkotlinx/coroutines/CoroutineDispatcher;", false, coroutines_dispatchers_io),
    ne!("Lkotlinx/coroutines/Dispatchers;", "getMain", "()Lkotlinx/coroutines/MainCoroutineDispatcher;", false, coroutines_dispatchers_main),
    ne!("Lkotlinx/coroutines/BuildersKt;", "runBlockingK", "(Lkotlin/coroutines/CoroutineContext;Lkotlin/jvm/functions/Function2;)Ljava/lang/Object;", false, coroutines_run_blocking),
    ne!("Lkotlinx/coroutines/BuildersKt;", "runBlockingK$default", "(Lkotlin/coroutines/CoroutineContext;Lkotlin/jvm/functions/Function2;ILjava/lang/Object;)Ljava/lang/Object;", false, coroutines_run_blocking),
    ne!("Lkotlinx/coroutines/TimeoutKt;", "withTimeout-KLykuaI", "(JLkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", false, coroutines_with_timeout),
    ne!("Lkotlinx/coroutines/TimeoutKt;", "withTimeoutOrNull-KLykuaI", "(JLkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", false, coroutines_with_timeout_or_null),
    ne!("Lkotlinx/coroutines/CancellableContinuationImpl;", "<init>", "(Lkotlin/coroutines/Continuation;I)V", true, cancellable_continuation_init),
    ne!("Lkotlinx/coroutines/CancellableContinuationImpl;", "initCancellability", "()V", true, cancellable_continuation_noop),
    ne!("Lkotlinx/coroutines/CancellableContinuationImpl;", "invokeOnCancellation", "(Lkotlin/jvm/functions/Function1;)V", true, cancellable_continuation_noop),
    ne!("Lkotlinx/coroutines/CancellableContinuationImpl;", "isCancelled", "()Z", true, cancellable_continuation_is_cancelled),
    ne!("Lkotlinx/coroutines/CancellableContinuationImpl;", "resume", "(Ljava/lang/Object;Lkotlin/jvm/functions/Function3;)V", true, cancellable_continuation_resume),
    ne!("Lkotlinx/coroutines/CancellableContinuationImpl;", "resumeWith", "(Ljava/lang/Object;)V", true, cancellable_continuation_resume_with),
    ne!("Lkotlinx/coroutines/CancellableContinuationImpl;", "getResult", "()Ljava/lang/Object;", true, cancellable_continuation_get_result),
    ne!("Lkotlinx/coroutines/CompletableDeferredKt;", "CompletableDeferred$default", "(Lkotlinx/coroutines/Job;ILjava/lang/Object;)Lkotlinx/coroutines/CompletableDeferred;", false, completable_deferred_default),
    ne!("Lkotlinx/coroutines/CompletableDeferredKt;", "CompletableDeferred", "(Ljava/lang/Object;)Lkotlinx/coroutines/CompletableDeferred;", false, completable_deferred_value),
    ne!("Lkotlinx/coroutines/BuildersKt;", "launch", "(Lkotlinx/coroutines/CoroutineScope;Lkotlin/coroutines/CoroutineContext;Lkotlinx/coroutines/CoroutineStart;Lkotlin/jvm/functions/Function2;)Lkotlinx/coroutines/Job;", false, coroutines_launch_default),
    ne!("Lkotlinx/coroutines/BuildersKt;", "launch$default", "(Lkotlinx/coroutines/CoroutineScope;Lkotlin/coroutines/CoroutineContext;Lkotlinx/coroutines/CoroutineStart;Lkotlin/jvm/functions/Function2;ILjava/lang/Object;)Lkotlinx/coroutines/Job;", false, coroutines_launch_default),
    ne!("Lkotlinx/coroutines/BuildersKt;", "async$default", "(Lkotlinx/coroutines/CoroutineScope;Lkotlin/coroutines/CoroutineContext;Lkotlinx/coroutines/CoroutineStart;Lkotlin/jvm/functions/Function2;ILjava/lang/Object;)Lkotlinx/coroutines/Deferred;", false, coroutines_async_default),
    ne!("Lkotlinx/coroutines/CoroutineScopeKt;", "coroutineScope", "(Lkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", false, coroutines_scope),
    ne!("Lkotlinx/coroutines/BuildersKt;", "withContext", "(Lkotlin/coroutines/CoroutineContext;Lkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", false, coroutines_with_context),
    ne!("Lkotlinx/coroutines/Deferred;", "await", "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", true, deferred_await),
    ne!("Lkotlinx/coroutines/CompletableDeferred;", "await", "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", true, deferred_await),
    ne!("Lkotlinx/coroutines/CompletableDeferred;", "join", "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", true, deferred_join),
    ne!("Lkotlinx/coroutines/CompletableDeferred;", "complete", "(Ljava/lang/Object;)Z", true, deferred_complete),
    ne!("Lkotlinx/coroutines/CompletableDeferred;", "completeExceptionally", "(Ljava/lang/Throwable;)Z", true, deferred_complete_exceptionally),
    ne!("Lkotlinx/coroutines/CompletableDeferred;", "isCompleted", "()Z", true, deferred_is_completed),
    ne!("Lkotlinx/coroutines/AwaitKt;", "awaitAll", "(Ljava/util/Collection;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", false, deferred_await_all),
    ne!("Lkotlinx/coroutines/AwaitKt;", "awaitAll", "([Lkotlinx/coroutines/Deferred;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", false, deferred_await_all_vararg),
    ne!("Lkotlinx/coroutines/sync/MutexKt;", "Mutex$default", "(ZILjava/lang/Object;)Lkotlinx/coroutines/sync/Mutex;", false, mutex_default),
    ne!("Lkotlinx/coroutines/sync/SemaphoreKt;", "Semaphore$default", "(IIILjava/lang/Object;)Lkotlinx/coroutines/sync/Semaphore;", false, semaphore_default),
    ne!("Lkotlinx/coroutines/sync/Semaphore;", "acquire", "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", true, semaphore_acquire),
    ne!("Lkotlinx/coroutines/sync/Semaphore;", "release", "()V", true, semaphore_release),
    ne!("Lkotlinx/coroutines/sync/Semaphore;", "release", "(I)V", true, semaphore_release),
    ne!("Lkotlinx/coroutines/sync/Semaphore;", "getAvailablePermits", "()I", true, semaphore_available),
    ne!("Lkotlinx/coroutines/sync/Mutex;", "lock", "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", true, mutex_lock),
    // wasm: Kotlin Mutex.lock/tryLock/unlock take an optional `owner: Any?` parameter.
    ne!("Lkotlinx/coroutines/sync/Mutex;", "lock", "(Ljava/lang/Object;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", true, mutex_lock),
    ne!("Lkotlinx/coroutines/sync/Mutex;", "tryLock", "()Z", true, mutex_try_lock),
    ne!("Lkotlinx/coroutines/sync/Mutex;", "tryLock", "(Ljava/lang/Object;)Z", true, mutex_try_lock),
    ne!("Lkotlinx/coroutines/sync/Mutex;", "unlock", "()V", true, mutex_unlock),
    ne!("Lkotlinx/coroutines/sync/Mutex;", "unlock", "(Ljava/lang/Object;)V", true, mutex_unlock),
    ne!("Lkotlinx/coroutines/sync/Mutex;", "isLocked", "()Z", true, mutex_is_locked),
    ne!("Lkotlinx/coroutines/SupervisorKt;", "SupervisorJob$default", "(Lkotlinx/coroutines/Job;ILjava/lang/Object;)Lkotlinx/coroutines/CompletableJob;", false, coroutines_supervisor_job_default),
    ne!("Lkotlinx/coroutines/SupervisorKt;", "supervisorScope", "(Lkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", false, coroutines_supervisor_scope),
    ne!("Lkotlinx/coroutines/Job;", "cancel$default", "(Lkotlinx/coroutines/Job;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V", false, coroutines_job_cancel_default),
    ne!("Lkotlinx/coroutines/Job;", "cancel", "()V", true, coroutines_job_cancel_default),
    ne!("Lkotlinx/coroutines/Job;", "cancel", "(Ljava/util/concurrent/CancellationException;)V", true, coroutines_job_cancel_default),
    ne!("Lkotlinx/coroutines/Job;", "isActive", "()Z", true, job_is_active),
    ne!("Lkotlinx/coroutines/Job;", "isCompleted", "()Z", true, job_is_completed),
    ne!("Lkotlinx/coroutines/Job;", "isCancelled", "()Z", true, job_is_cancelled),
    ne!("Lkotlinx/coroutines/Job;", "join", "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", true, job_join),
    ne!("Lkotlinx/coroutines/CompletableJob;", "cancel", "()V", true, coroutines_job_cancel_default),
    ne!("Lkotlinx/coroutines/CompletableJob;", "cancel", "(Ljava/util/concurrent/CancellationException;)V", true, coroutines_job_cancel_default),
    ne!("Lkotlinx/coroutines/CompletableJob;", "isActive", "()Z", true, job_is_active),
    ne!("Lkotlinx/coroutines/CompletableJob;", "isCompleted", "()Z", true, job_is_completed),
    ne!("Lkotlinx/coroutines/CompletableJob;", "isCancelled", "()Z", true, job_is_cancelled),
    ne!("Lkotlinx/coroutines/CompletableJob;", "join", "(Lkotlin/coroutines/Continuation;)Ljava/lang/Object;", true, job_join),
    ne!("Lkotlinx/coroutines/CoroutineScopeKt;", "cancel$default", "(Lkotlinx/coroutines/CoroutineScope;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V", false, coroutines_job_cancel_default),
    ne!("Lkotlinx/coroutines/CoroutineScopeKt;", "cancel$default", "(Lkotlinx/coroutines/CoroutineScope;Ljava/lang/Throwable;ILjava/lang/Object;)V", false, coroutines_job_cancel_default),
    ne!("Lkotlinx/coroutines/CoroutineScopeKt;", "cancel$default", "(Lkotlinx/coroutines/CoroutineScope;Ljava/lang/String;Ljava/lang/Throwable;ILjava/lang/Object;)V", false, coroutines_job_cancel_default),
    ne!("Lkotlinx/coroutines/CoroutineScopeKt;", "isActive", "(Lkotlinx/coroutines/CoroutineScope;)Z", false, coroutines_is_active),
    ne!("Lkotlinx/coroutines/MainCoroutineDispatcher;", "getImmediate", "()Lkotlinx/coroutines/MainCoroutineDispatcher;", true, coroutines_get_immediate),
    ne!("Lkotlinx/coroutines/DelayKt;", "delay", "(JLkotlin/coroutines/Continuation;)Ljava/lang/Object;", false, coroutines_delay),
    ne!("Lkotlinx/coroutines/DelayKt;", "delay-VtjQ1oo", "(JLkotlin/coroutines/Continuation;)Ljava/lang/Object;", false, coroutines_delay),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::error::JvmError;

    const CONTINUATION: &str = "Lkotlinx/coroutines/CancellableContinuationImpl;";

    fn new_vm() -> Vm {
        Vm::new(Vec::new(), Box::new(Vec::new())).unwrap()
    }

    fn new_continuation(vm: &mut Vm) -> JValue {
        let class = vm.ensure_class_by_desc(CONTINUATION).unwrap();
        let cont = JValue::Obj(vm.alloc_instance(class).unwrap());
        cancellable_continuation_init(vm, &[cont, JValue::Null, JValue::Int(1)]).unwrap();
        cont
    }

    fn get_result(vm: &mut Vm, cont: JValue) -> Result<JValue, JvmError> {
        vm.invoke_virtual_args(cont, "getResult", "()Ljava/lang/Object;", vec![])
    }

    fn resume_with(vm: &mut Vm, cont: JValue, result: JValue) -> Result<JValue, JvmError> {
        vm.invoke_virtual_args(cont, "resumeWith", "(Ljava/lang/Object;)V", vec![result])
    }

    fn thrown(vm: &Vm, result: Result<JValue, JvmError>) -> (u32, String, String) {
        let Err(JvmError::Uncaught(id)) = result else {
            panic!("expected a Java exception");
        };
        let class = vm.class_desc_str(vm.arena.objects[id as usize].class);
        let message = match vm.payload_of(JValue::Obj(id)) {
            Some(Native::Throwable { message, .. }) => message.clone().unwrap_or_default(),
            _ => panic!("not a throwable"),
        };
        (id, class, message)
    }

    #[test]
    fn continuation_returns_resumed_values_including_null() {
        let mut vm = new_vm();
        let value = vm.alloc_string("response");

        let cont = new_continuation(&mut vm);
        vm.invoke_virtual_args(
            cont,
            "resume",
            "(Ljava/lang/Object;Lkotlin/jvm/functions/Function3;)V",
            vec![value, JValue::Null],
        )
        .unwrap();
        assert_eq!(get_result(&mut vm, cont).unwrap(), value);

        let cont = new_continuation(&mut vm);
        resume_with(&mut vm, cont, JValue::Null).unwrap();
        assert_eq!(get_result(&mut vm, cont).unwrap(), JValue::Null);
    }

    #[test]
    fn continuation_rethrows_the_original_exception() {
        let mut vm = new_vm();
        let error = vm.throwable_of("Ljava/io/IOException;", "connection reset");
        let failure = alloc(
            &mut vm,
            "Lkotlin/Result$Failure;",
            Native::ResultFailure(JValue::Obj(error)),
        )
        .unwrap_or_else(|_| panic!("alloc failure"));

        let cont = new_continuation(&mut vm);
        resume_with(&mut vm, cont, failure).unwrap();
        let result = get_result(&mut vm, cont);
        assert_eq!(
            thrown(&vm, result),
            (
                error,
                "java.io.IOException".to_string(),
                "connection reset".to_string()
            )
        );
    }

    #[test]
    fn continuation_rejects_missing_and_repeated_resume() {
        let mut vm = new_vm();
        let cont = new_continuation(&mut vm);
        let result = get_result(&mut vm, cont);
        let (_, class, message) = thrown(&vm, result);
        assert_eq!(class, "java.lang.IllegalStateException");
        assert!(message.contains("not resumed synchronously"), "{message}");

        resume_with(&mut vm, cont, JValue::Null).unwrap();
        let result = resume_with(&mut vm, cont, JValue::Null);
        assert_eq!(thrown(&vm, result).1, "java.lang.IllegalStateException");
    }

    #[test]
    fn continuation_result_survives_gc() {
        let mut vm = new_vm();
        for failed in [false, true] {
            let stored = JValue::Obj(vm.throwable_of("Ljava/io/IOException;", "kept"));
            let cont = new_continuation(&mut vm);
            let result = if failed { Err(stored) } else { Ok(stored) };
            cancellable_continuation_complete(&mut vm, cont, result)
                .unwrap_or_else(|_| panic!("complete"));
            vm.gc(&[cont.as_obj()]);
            assert!(matches!(
                vm.payload_of(stored),
                Some(Native::Throwable { message: Some(m), .. }) if m == "kept"
            ));
        }
    }

    #[test]
    fn continuation_is_a_kotlin_continuation() {
        let mut vm = new_vm();
        let class = vm.ensure_class_by_desc(CONTINUATION).unwrap();
        let iface = vm
            .ensure_class_by_desc("Lkotlin/coroutines/Continuation;")
            .unwrap();
        assert!(vm.is_assignable(class, iface).unwrap());
    }
}

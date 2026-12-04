use super::{
    ScriptError, ScriptOutput, TestResult, MAX_CAPTURE_BYTES, MAX_ENTRY_BYTES, MAX_LOGS,
    MAX_TEST_RESULTS, TIME_LIMIT_ERROR,
};
use rquickjs::context::EvalOptions;
use rquickjs::function::{Opt, Rest};
use rquickjs::{Coerced, Context, Ctx, Error, Exception, FromJs, Function, Object, Runtime, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[path = "allocator.rs"]
mod allocator;
use allocator::BoundedAllocator;

const SCRIPT_HEAP_LIMIT: usize = 64 * 1024 * 1024;
const SCRIPT_STACK_LIMIT: usize = 256 * 1024;
const SCRIPT_DEADLINE: Duration = Duration::from_millis(750);
const MEMORY_LIMIT_ERROR: &str = "Script exceeded the memory limit.";
const STACK_LIMIT_ERROR: &str = "Script exceeded the call stack limit.";
const LOG_COUNT_ERROR: &str = "Script exceeded the 500-entry console log limit.";
const TEST_COUNT_ERROR: &str = "Script exceeded the 500-result assertion limit.";
const CAPTURE_BYTES_ERROR: &str = "Script exceeded the 64 KiB capture limit.";
const ENTRY_BYTES_ERROR: &str = "Script output entry exceeded 8 KiB.";

#[derive(Default)]
struct Capture {
    output: RefCell<ScriptOutput>,
    bytes: Cell<usize>,
    limit_error: Cell<Option<&'static str>>,
}

impl Capture {
    fn mark_limit(&self, message: &'static str) {
        if self.limit_error.get().is_none() {
            self.limit_error.set(Some(message));
        }
    }

    fn reject(&self, ctx: &Ctx<'_>, message: &'static str) -> Error {
        self.mark_limit(message);
        Exception::throw_range(ctx, message)
    }

    fn check(&self, ctx: &Ctx<'_>) -> rquickjs::Result<()> {
        match self.limit_error.get() {
            Some(message) => Err(Exception::throw_range(ctx, message)),
            None => Ok(()),
        }
    }

    fn check_log_slot(&self, ctx: &Ctx<'_>) -> rquickjs::Result<()> {
        self.check(ctx)?;
        if self.output.borrow().logs.len() >= MAX_LOGS {
            return Err(self.reject(ctx, LOG_COUNT_ERROR));
        }
        Ok(())
    }

    fn check_test_slot(&self, ctx: &Ctx<'_>) -> rquickjs::Result<()> {
        self.check(ctx)?;
        if self.output.borrow().test_results.len() >= MAX_TEST_RESULTS {
            return Err(self.reject(ctx, TEST_COUNT_ERROR));
        }
        Ok(())
    }

    fn reserve_bytes(&self, ctx: &Ctx<'_>, bytes: usize) -> rquickjs::Result<()> {
        if bytes > MAX_ENTRY_BYTES {
            return Err(self.reject(ctx, ENTRY_BYTES_ERROR));
        }
        if self.bytes.get() + bytes > MAX_CAPTURE_BYTES {
            return Err(self.reject(ctx, CAPTURE_BYTES_ERROR));
        }
        self.bytes.set(self.bytes.get() + bytes);
        Ok(())
    }
}

pub(super) fn run_engine(
    script: &str,
    response_body: &str,
    response_status: u16,
    response_headers: &str,
) -> Result<ScriptOutput, ScriptError> {
    run_engine_with_limits(
        script,
        response_body,
        response_status,
        response_headers,
        Instant::now() + SCRIPT_DEADLINE,
        SCRIPT_HEAP_LIMIT,
    )
}

fn run_engine_with_limits(
    script: &str,
    response_body: &str,
    response_status: u16,
    response_headers: &str,
    deadline: Instant,
    heap_limit: usize,
) -> Result<ScriptOutput, ScriptError> {
    let capture = Rc::new(Capture::default());
    let heap_exhausted = Rc::new(Cell::new(false));
    let runtime =
        Runtime::new_with_alloc(BoundedAllocator::new(heap_limit, heap_exhausted.clone()))
            .map_err(engine_error)?;
    runtime.set_max_stack_size(SCRIPT_STACK_LIMIT);
    let interrupt_capture = capture.clone();
    let interrupt_heap = heap_exhausted.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        if interrupt_heap.get() {
            interrupt_capture.mark_limit(MEMORY_LIMIT_ERROR);
        }
        if Instant::now() >= deadline {
            interrupt_capture.mark_limit(TIME_LIMIT_ERROR);
        }
        interrupt_capture.limit_error.get().is_some()
    })));

    // No module loader is registered. This context does not install QuickJS's native std/os modules.
    let context = Context::full(&runtime).map_err(engine_error)?;
    let evaluation = context.with(|ctx| {
        register_globals(
            &ctx,
            capture.clone(),
            response_body,
            response_status,
            response_headers,
        )
        .map_err(engine_error)?;
        let mut options = EvalOptions::default();
        options.strict = false; // Saved scripts use normal JavaScript global-script semantics.
        match ctx.eval_with_options::<(), _>(script, options) {
            Ok(()) => Ok(None),
            Err(error) => Ok(Some(exception_text(&ctx, error, &capture))),
        }
    })?;

    if heap_exhausted.get() {
        capture.mark_limit(MEMORY_LIMIT_ERROR);
    }
    if Instant::now() >= deadline {
        capture.mark_limit(TIME_LIMIT_ERROR);
    }

    let mut output = capture.output.take();
    output.error = capture.limit_error.get().map(str::to_string).or(evaluation);
    Ok(output)
}

fn engine_error(error: Error) -> ScriptError {
    ScriptError::Execution(error.to_string())
}

fn register_globals<'js>(
    ctx: &Ctx<'js>,
    capture: Rc<Capture>,
    body: &str,
    status: u16,
    headers: &str,
) -> rquickjs::Result<()> {
    let response = Object::new(ctx.clone())?;
    response.set("status", status)?;
    response.set("body", body)?;
    response.set("headers", headers)?;
    let api = Object::new(ctx.clone())?;
    api.set("response", response)?;

    let console = Object::new(ctx.clone())?;
    for level in ["log", "info", "warn", "error"] {
        let capture = capture.clone();
        let log = move |ctx: Ctx<'js>, Rest(args): Rest<Value<'js>>| {
            capture_log(&ctx, &capture, level, args)
        };
        console.set(level, Function::new(ctx.clone(), log)?.with_name(level)?)?;
    }
    let test = move |ctx: Ctx<'js>, Opt(name): Opt<Value<'js>>, Opt(assertion): Opt<Value<'js>>| {
        capture_test(&ctx, &capture, name, assertion)
    };
    let test = Function::new(ctx.clone(), test)?.with_name("test")?;
    test.set_length(2)?;

    let globals = ctx.globals();
    globals.set("api900", api)?;
    globals.set("console", console)?;
    globals.set("test", test)?;
    Ok(())
}

fn capture_log<'js>(
    ctx: &Ctx<'js>,
    capture: &Capture,
    level: &str,
    args: Vec<Value<'js>>,
) -> rquickjs::Result<()> {
    capture.check_log_slot(ctx)?;
    let mut line = format!("{level}: ");
    for (index, value) in args.into_iter().enumerate() {
        if index > 0 {
            line.push(' ');
        }
        match value_text(ctx, value, capture) {
            Ok(text) => line.push_str(&text),
            Err(error) => {
                capture.check(ctx)?;
                if error.is_exception() || ctx.has_exception() {
                    let _ = exception_text(ctx, error, capture);
                    capture.check(ctx)?;
                }
                line.push_str("<unprintable>");
            }
        }
        if line.len() > MAX_ENTRY_BYTES {
            return Err(capture.reject(ctx, ENTRY_BYTES_ERROR));
        }
    }
    // A user-defined string conversion can call console.log again before returning.
    capture.check_log_slot(ctx)?;
    capture.reserve_bytes(ctx, line.len())?;
    capture.output.borrow_mut().logs.push(line);
    Ok(())
}

fn capture_test<'js>(
    ctx: &Ctx<'js>,
    capture: &Capture,
    name: Option<Value<'js>>,
    assertion: Option<Value<'js>>,
) -> rquickjs::Result<bool> {
    capture.check_test_slot(ctx)?;
    let name = match name {
        Some(name) => value_text(ctx, name, capture)?,
        None => "<unnamed>".to_string(),
    };
    let outcome = match assertion {
        Some(value) => match value.as_function() {
            Some(callback) => callback.call::<_, Value<'js>>(()),
            None => Ok(value),
        },
        None => Ok(Value::new_undefined(ctx.clone())),
    };
    let (passed, message) = match outcome {
        Ok(value) if value.is_promise() => (false, "assertions must be synchronous".to_string()),
        Ok(value) => {
            if Coerced::<bool>::from_js(ctx, value)?.0 {
                (true, String::new())
            } else {
                (false, "assertion failed".to_string())
            }
        }
        Err(error) => (false, exception_text(ctx, error, capture)),
    };
    capture.check_test_slot(ctx)?;
    capture.reserve_bytes(ctx, name.len() + message.len())?;
    capture.output.borrow_mut().test_results.push(TestResult {
        name,
        passed,
        message,
    });
    Ok(passed)
}

fn value_text<'js>(
    ctx: &Ctx<'js>,
    value: Value<'js>,
    capture: &Capture,
) -> rquickjs::Result<String> {
    let string = Coerced::<rquickjs::String>::from_js(ctx, value)?
        .0
        .to_cstring()?;
    // Check the JS buffer before copying it into host-owned Rust storage.
    if string.len() > MAX_ENTRY_BYTES {
        return Err(capture.reject(ctx, ENTRY_BYTES_ERROR));
    }
    let text = String::from_utf8_lossy(string.as_bytes());
    if text.len() > MAX_ENTRY_BYTES {
        return Err(capture.reject(ctx, ENTRY_BYTES_ERROR));
    }
    Ok(text.into_owned())
}

fn exception_text(ctx: &Ctx<'_>, error: Error, capture: &Capture) -> String {
    if error.is_exception() || ctx.has_exception() {
        let thrown = ctx.catch();
        if capture.limit_error.get().is_some() {
            return "Script limit exceeded.".to_string();
        }
        if let Ok(text) = value_text(ctx, thrown, capture) {
            if text == "RangeError: Maximum call stack size exceeded" {
                capture.mark_limit(STACK_LIMIT_ERROR);
            }
            return text;
        }
        if ctx.has_exception() {
            let _ = ctx.catch();
        }
        return "Script threw an exception.".to_string();
    }
    error.to_string()
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;

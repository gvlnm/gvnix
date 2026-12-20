//! Wiring the evaluator to the stage: the value to `out`, GNU's messages to `err`, and
//! the exit status GNU would use (spec card §7.1): 0 when the value is neither null nor
//! 0, 1 when it is (the value is still printed), 2 for a syntax, argument or regex
//! error, 3 for a failed write (the core's report, `FAILURE_EXIT`).

use crate::args::{Display, ExprArgs};
use crate::engine;
use gvnix_applet_api::prelude::*;

pub fn run(a: &ExprArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        // `--help` and `--version` as the only argument: the text on stdout, exit 0.
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }

    // The locale decides the codeset (character counting, regex decoding, the quoting
    // of error messages) and the collation (string comparison), spec card §7.5, §7.7.
    let _codeset = gvnix_applet_api::locale::CodesetScope::for_run(ctx);
    let operands: Vec<Vec<u8>> = a
        .operands
        .iter()
        // `&OsString` is not `&OsStr` as a function reference, so this one stays a closure
        .map(|s| crate::platform::os_bytes(s))
        .collect();
    let coll = Collation::from_ctx(ctx);
    let env = engine::Env { coll: &coll };

    match engine::eval(&operands, &env) {
        Ok(value) => {
            // The value, then a newline; a lone operand prints as given (spec card §7.4).
            let line: Vec<u8> = match &value {
                engine::NumOrStr::Num(num) => num.to_string().into_bytes(),
                engine::NumOrStr::Str(bytes) => bytes.clone(),
            };
            io.out().line(&line);
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            // A failed write is GNU's `expr: write error: <errno text>`, exit 3 (spec card
            // §7.1). The core takes the error at the flush, like `find` (its close_stdout).
            let _ = io.out().flush();
            if let Some(e) = io.out().take_error()
                && e.kind() != std::io::ErrorKind::BrokenPipe
            {
                let msg = format!("expr: write error: {}\n", gvnix_applet_api::error_text(&e));
                let _ = io.err().bytes(msg.as_bytes());
                return Ok(Status::code(3));
            }
            // GNU: the status is 0 when the value is neither null nor 0, else 1
            // (spec card §7.1).
            Ok(if engine::is_truthy(&value) {
                Status::OK
            } else {
                Status::code(1)
            })
        }
        Err(e) => {
            // `expr: <message>`, exit 2 (spec card §7.2). The message may quote the
            // offending operand in the locale's style; the codeset scope above is live.
            let _ = io.out().flush();
            let msg = format!("expr: {e}\n");
            io.err().bytes(msg.as_bytes());
            Ok(Status::code(2))
        }
    }
}

#[cfg(test)]
mod tests {
    fn run(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Expr>(args, b"")
    }

    #[test]
    fn help_and_version_are_stdout_exit_0() {
        let out = run(&["--help"]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("Usage: expr EXPRESSION"));
        let out = run(&["--version"]);
        assert_eq!(out.code, 0);
        assert!(
            String::from_utf8_lossy(&out.stdout)
                .starts_with("expr (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    #[test]
    fn falsy_values_print_and_exit_1() {
        let out = run(&["0"]);
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"0\n");
        let out = run(&[""]);
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"\n");
        let out = run(&["1", "+", "1"]);
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"2\n");
    }

    #[test]
    fn errors_go_to_stderr_exit_2() {
        let out = run(&["1", "+"]);
        assert_eq!(out.code, 2);
        assert!(out.stdout.is_empty());
        assert!(out.stderr.starts_with(b"expr: syntax error"));
        let out = run(&["1", "/", "0"]);
        assert_eq!(out.code, 2);
        assert!(out.stderr.starts_with(b"expr: division by zero"));
        let out = run(&["1", "+", "x"]);
        assert_eq!(out.code, 2);
        assert!(out.stderr.starts_with(b"expr: non-integer argument"));
    }

    #[test]
    fn missing_operand_is_usage_exit_2() {
        let out = run(&[]);
        assert_eq!(out.code, 2);
        assert!(!out.stderr.is_empty());
    }
}

//! `nicemailer-tui`: the terminal interface of NiceMailer, a thin client of
//! the core's socket (`specifications/tui.md`). Like the CLI, everything it
//! prints is in English. The logic lives in the library (`src/lib.rs`), so
//! the tests link the same code.

fn main() -> std::process::ExitCode {
    nm_tui::main()
}

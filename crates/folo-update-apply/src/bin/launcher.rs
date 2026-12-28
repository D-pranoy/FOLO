//! The launcher of an archive install: `folo` in the packages
//! (docs/specs/archive-install.md).

use std::path::Path;

use folo_update_apply::{ApplyError, Launcher};

/// Prints warnings and errors: what a service's log or a terminal shows.
struct Print;

impl log::Log for Print {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("{}", record.args());
        }
    }

    fn flush(&self) {}
}

fn main() {
    if log::set_logger(&Print).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let run = || -> Result<i32, ApplyError> {
        let executable = std::env::current_exe()?;
        let launcher = Launcher::try_from(Path::new(&executable))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(launcher.run(&args))
    };
    std::process::exit(run().unwrap_or_else(|why| {
        eprintln!("FOLO can't start: {why}");
        1
    }));
}

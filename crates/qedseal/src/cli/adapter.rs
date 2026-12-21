//! `qedseal adapter <language>`: run a built-in language adapter, speaking
//! adapter protocol v0 on stdin and stdout. `qedseal run` starts it; people
//! rarely run it by hand.

use crate::core::errors::{ErrorKind, QedError, QedResult};
use crate::core::output::Globals;
use crate::core::syntax::Lang;
use clap::Parser;

#[derive(Debug, Parser)]
pub struct Args {
    /// The language: go, rust, java, kotlin, csharp, php, ruby, c, cpp, scala, swift, dart or elixir.
    pub language: String,
}

pub fn run(args: Args, _g: &Globals) -> QedResult<i32> {
    let lang = Lang::from_id(&args.language)
        .filter(|l| crate::native::toolchain(*l).is_some())
        .ok_or_else(|| {
            QedError::new(
                ErrorKind::Usage,
                format!("no built-in adapter for `{}`", args.language),
            )
            .next(
                "qedseal adapter go|rust|java|kotlin|csharp|php|ruby|c|cpp|scala|swift|dart|elixir",
            )
        })?;
    Ok(crate::native::server::serve(lang))
}

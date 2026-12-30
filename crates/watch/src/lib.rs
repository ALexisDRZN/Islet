//! Lo que pasa en la PC (`Watch`) y el lanzador (`Launcher`, `query`, `text`).
//!
//! Los observadores comparten un solo hilo que duerme hasta que Windows avisa. Nada de lo observado se guarda en
//! disco; el lanzador solo recuerda cuántas veces se abrió cada programa.
pub mod calc;
pub mod downloads;
pub mod front;
pub mod jobs;
pub mod keyboard;
pub mod launcher;
pub mod privacy;
pub mod programs;
pub mod query;
mod search;
pub mod text;
pub mod units;
mod util;
mod watch;

pub use downloads::{Download, Finished};
pub use front::{Front, Monitor};
pub use jobs::Job;
pub use keyboard::Layout;
pub use launcher::{App, Launcher, LauncherEvent, Usage};
pub use privacy::{AppUse, InUse};
pub use programs::Program;
pub use query::{query, Answer, Command, Context, Kind};
pub use text::TextTool;
pub use watch::{Observer, Watch, WatchCallback, WatchEvent};

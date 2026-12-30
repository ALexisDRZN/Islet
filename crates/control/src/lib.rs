//! Mandos rápidos: volumen por programa, brillo, radios, VPN, energía, No molestar, batería de dispositivos
//! Bluetooth y escritorio limpio. Cada servicio es independiente: se enciende con `start` y se apaga al soltarlo.
//!
//! La decisión de qué hacer vive en tipos que hablan con Windows a través de un trait, para probarla sin cambiar nada.
mod apps;
mod batteries;
mod brightness;
mod ddc;
mod desktop;
mod mixer;
mod network;
mod power;
mod profile;
mod quiet;
mod radios;
mod util;
mod vpn;
mod wmi;

pub use batteries::{Batteries, BatteryEvent, Device};
pub use brightness::{Brightness, BrightnessEvent, Screen};
pub use desktop::{icons_hidden_by_user, Desktop, DesktopEvent};
pub use mixer::{Mixer, MixerEvent, Program};
pub use power::{power, PowerOrder};
pub use quiet::{Quiet, QuietEvent, QuietState, QUIET_SPANS};
pub use radios::{open_radio_settings, Radios, RadiosEvent, RadiosState};
pub use vpn::{open_vpn_settings, Vpn, VpnEvent, VpnState, Vpns};

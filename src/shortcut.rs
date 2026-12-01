// SPDX-License-Identifier: GPL-3.0-only

//! The keyboard shortcut: `--toggle` asks the Orbit on the panel, over the
//! session bus, to open or close its popup, as a click on its button does.

use cosmic::iced::{Subscription, stream};
use futures::{SinkExt, StreamExt, channel::mpsc};

/// A name under the app's own, which a Flatpak may own and call.
const NAME: &str = "io.github.danielhanzs.CosmicExtAppletOrbit.Applet";
const PATH: &str = "/io/github/danielhanzs/CosmicExtAppletOrbit";

struct Applet {
    toggles: mpsc::Sender<()>,
}

#[zbus::interface(name = "io.github.danielhanzs.CosmicExtAppletOrbit.Applet")]
impl Applet {
    async fn toggle(&mut self) {
        _ = self.toggles.try_send(());
    }
}

/// Every toggle asked for. cosmic-panel can run one Orbit per screen: the
/// first answers, the others wait in line for the name in case it goes.
pub fn subscription() -> Subscription<()> {
    Subscription::run(|| {
        stream::channel(4, async |mut out| {
            let (tx, mut rx) = mpsc::channel(4);
            let served = async {
                let bus = crate::bus::session().await?;
                bus.object_server().at(PATH, Applet { toggles: tx }).await?;
                bus.request_name_with_flags(NAME, Default::default()).await?;
                zbus::Result::Ok(())
            }
            .await;
            if let Err(err) = served {
                tracing::warn!("no keyboard shortcut: {err}");
            }
            while rx.next().await.is_some() {
                _ = out.send(()).await;
            }
            futures::future::pending().await
        })
    })
}

/// `--toggle`: the call, without a window of our own. 1 when no Orbit answers.
pub fn send() -> i32 {
    let call = async {
        let bus = zbus::Connection::session().await?;
        bus.call_method(Some(NAME), PATH, Some(NAME), "Toggle", &()).await?;
        zbus::Result::Ok(())
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    match runtime.block_on(async { tokio::time::timeout(std::time::Duration::from_secs(5), call).await }) {
        Ok(Ok(())) => 0,
        Ok(Err(err)) => {
            eprintln!("No Orbit on the panel to open: {err}");
            1
        }
        Err(_) => {
            eprintln!("Orbit on the panel didn't answer.");
            1
        }
    }
}

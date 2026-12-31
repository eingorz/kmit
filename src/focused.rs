//! The focused window on GNOME, recorded through Mutter's own screen cast
//! interface, which asks nothing. It is not a public API: every failure here
//! only means that the portal's picker is used instead.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::StreamExt;
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath, Variant, message};

const SERVICE: &str = "org.gnome.Mutter.ScreenCast";
const SESSION: &str = "org.gnome.Mutter.ScreenCast.Session";
const STREAM: &str = "org.gnome.Mutter.ScreenCast.Stream";
/// A key press must not be left waiting.
const TIMEOUT: Duration = Duration::from_secs(1);

type Properties = HashMap<&'static str, Variant<'static>>;

/// A running screen cast. It ends with its D-Bus connection.
pub struct Focused {
    connection: Connection,
    session: OwnedObjectPath,
    pub node_id: u32,
}

impl Focused {
    pub async fn record() -> Result<Self> {
        tokio::time::timeout(TIMEOUT, Self::start())
            .await
            .context("Mutter did not answer in time")?
    }

    async fn start() -> Result<Self> {
        let connection = Connection::session().await?;
        let session: OwnedObjectPath = connection
            .call_method(
                Some(SERVICE),
                "/org/gnome/Mutter/ScreenCast",
                Some(SERVICE),
                "CreateSession",
                &(Properties::new()),
            )
            .await?
            .body()
            .deserialize()?;
        // Without a `window-id` Mutter takes the focused window. The cursor is
        // left out: its movement would count as frames.
        let properties = Properties::from([("cursor-mode", Variant::from(0u32))]);
        let stream: OwnedObjectPath = connection
            .call_method(
                Some(SERVICE),
                &session,
                Some(SESSION),
                "RecordWindow",
                &(properties),
            )
            .await?
            .body()
            .deserialize()?;
        let rule = MatchRule::builder()
            .msg_type(message::Type::Signal)
            .interface(STREAM)
            .member("PipeWireStreamAdded")
            .path(stream.clone())
            .build()?;
        // Listening before the start, or the node could be missed.
        let mut added = MessageStream::for_match_rule(rule, &connection, None).await?;
        connection
            .call_method(Some(SERVICE), &session, Some(SESSION), "Start", &())
            .await?;
        let node_id = added
            .next()
            .await
            .context("the session ended")??
            .body()
            .deserialize()?;
        Ok(Self {
            connection,
            session,
            node_id,
        })
    }

    /// Resolves when Mutter ends the session, as it does when the window closes.
    pub async fn closed(&self) -> Result<impl Future<Output = ()> + Send + 'static> {
        let rule = MatchRule::builder()
            .msg_type(message::Type::Signal)
            .interface(SESSION)
            .member("Closed")
            .path(self.session.clone())
            .build()?;
        let mut closed = MessageStream::for_match_rule(rule, &self.connection, None).await?;
        Ok(async move {
            closed.next().await;
        })
    }
}

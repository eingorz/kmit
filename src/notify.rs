//! One desktop notification through `org.freedesktop.Notifications`.

use std::collections::HashMap;
use std::time::Duration;

use tokio::runtime::Runtime;
use zbus::{Connection, Variant};

/// A desktop that cannot show it is not an error worth telling anyone about,
/// and one that does not answer must not keep Kmit from closing.
pub fn send(runtime: &Runtime, body: &str) {
    let _ = runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(1), notify(body)).await });
}

async fn notify(body: &str) -> zbus::Result<()> {
    let connection = Connection::session().await?;
    let actions: [&str; 0] = [];
    let hints: HashMap<&str, Variant<'_>> = HashMap::new();
    connection
        .call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(
                "Kmit",
                0u32,
                "dev.kmit",
                "Kmit",
                body,
                &actions[..],
                hints,
                -1i32,
            ),
        )
        .await?;
    Ok(())
}

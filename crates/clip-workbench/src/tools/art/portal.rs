//! Screenshot portal for compositors without direct screen copying.
use futures_util::StreamExt;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use zbus::{
    Connection, Proxy,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SERVICE: &str = "org.freedesktop.portal.Desktop";

async fn request(cancel: &AtomicBool) -> Result<PathBuf> {
    let bus = Connection::session().await?;
    let portal = Proxy::new(
        &bus,
        SERVICE,
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Screenshot",
    )
    .await?;
    let token = format!("clip_{}", uuid::Uuid::new_v4().simple());
    let sender = bus
        .unique_name()
        .ok_or("Missing portal connection name")?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let handle = Proxy::new(
        &bus,
        SERVICE,
        path.as_str(),
        "org.freedesktop.portal.Request",
    )
    .await?;
    // Register before Screenshot, as an already approved request may finish immediately.
    let mut events = handle.receive_signal("Response").await?;
    let options = HashMap::from([
        ("handle_token", Value::from(token.as_str())),
        ("interactive", Value::from(false)),
    ]);
    let actual: OwnedObjectPath = portal.call("Screenshot", &("", options)).await?;
    if actual.as_str() != path {
        return Err("Unexpected portal request handle".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    let message = loop {
        tokio::select! {
            message=events.next()=>break message.ok_or("Screenshot portal closed")?,
            _=tokio::time::sleep(Duration::from_millis(100))=>{
                if cancel.load(Ordering::Relaxed)||tokio::time::Instant::now()>=deadline{
                    let _:zbus::Result<()>=handle.call("Close",&()).await;
                    return Err("Screen capture cancelled".into());
                }
            }
        }
    };
    screenshot_path(message)
}

fn screenshot_path(message: zbus::Message) -> Result<PathBuf> {
    let (status, mut values): (u32, HashMap<String, OwnedValue>) = message.body().deserialize()?;
    if status != 0 {
        return Err("Screen capture cancelled or denied by the desktop".into());
    }
    let uri = String::try_from(values.remove("uri").ok_or("No screenshot returned")?)?;
    url::Url::parse(&uri)?
        .to_file_path()
        .map_err(|_| "Expected a local screenshot".into())
}

pub(super) fn capture(cancel: &AtomicBool) -> Result<egui::ColorImage> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let path = runtime.block_on(request(cancel))?;
    let file = little_clip_core::file_source::open_regular_file(&path, true)?;
    let reader = image::ImageReader::new(std::io::BufReader::new(file)).with_guessed_format()?;
    let decoder = reader.into_decoder()?;
    let (w, h) = image::ImageDecoder::dimensions(&decoder);
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 33_554_432 {
        return Err("Unsupported screenshot dimensions".into());
    }
    let image = image::DynamicImage::from_decoder(decoder)?.into_rgb8();
    Ok(egui::ColorImage::from_rgb(
        [w as usize, h as usize],
        image.as_raw(),
    ))
}

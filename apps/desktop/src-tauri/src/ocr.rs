//! Local suggestions only. Never send a receipt to an OCR service.
#[tauri::command]
pub async fn receipt_text(data: String) -> Vec<String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || {
            let bytes = data_encoding::BASE64.decode(data.as_bytes()).ok()?;
            if bytes.len() > 100 * 1024 * 1024
                || !(bytes.starts_with(b"\xff\xd8\xff") || bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
            {
                return None;
            }
            recognize(&bytes).ok()
        })
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        let _ = data;
        Vec::new()
    }
}

#[cfg(windows)]
fn recognize(bytes: &[u8]) -> windows::core::Result<Vec<String>> {
    use windows::{
        Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat},
        Media::Ocr::OcrEngine,
        Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
    };
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let limit = OcrEngine::MaxImageDimension()?;
    if decoder.PixelWidth()?.max(decoder.PixelHeight()?) > limit {
        return Ok(vec![]);
    }
    let bitmap = decoder
        .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore)?
        .join()?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let lines = engine.RecognizeAsync(&bitmap)?.join()?.Lines()?;
    // Windows can return the entire left column before the right column.
    // Rejoin neighbouring fragments by baseline before looking for totals.
    let mut fragments = Vec::new();
    for index in 0..lines.Size()?.min(300) {
        let line = lines.GetAt(index)?;
        let words = line.Words()?;
        if words.Size()? == 0 {
            continue;
        }
        let r = words.GetAt(0)?.BoundingRect()?;
        fragments.push((
            r.Y + r.Height / 2.0,
            r.X,
            r.Height,
            line.Text()?.to_string(),
        ));
    }
    fragments.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut rows = Vec::new();
    let mut rest = fragments.as_mut_slice();
    while let Some(first) = rest.first() {
        let count = rest
            .iter()
            .take_while(|w| w.0 - first.0 <= first.2.max(w.2) * 0.55)
            .count();
        let (row, tail) = rest.split_at_mut(count.max(1));
        row.sort_by(|a, b| a.1.total_cmp(&b.1));
        rows.push(
            row.iter()
                .map(|v| v.3.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
        rest = tail;
    }
    Ok(rows)
}

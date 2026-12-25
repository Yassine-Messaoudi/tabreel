//! Turns a replay into a short GIF that can be posted anywhere.
use crate::chrome::Chrome;
use gif::{Encoder, Frame, Repeat};
use serde_json::{Value, json};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

/// `steps` counts from 1 and includes both ends.
pub fn make(replay: &Path, out: &Path, steps: Option<(usize, usize)>, credit: bool) -> Result<(), String> {
    let html = std::fs::read_to_string(replay).map_err(|e| format!("Could not read {}: {e}", replay.display()))?;
    let data = read(&html, steps, credit).map_err(|e| format!("{}: {e}", replay.display()))?;
    let mut chrome = Chrome::launch(false)?;
    let info = chrome.eval(&format!("{}\n__clip.load({data})", include_str!("clip.js")))?;
    let size = |name: &str| info[name].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or("Could not draw the clip.");
    let (width, height) = (size("width")?, size("height")?);

    // Write next to the target first, so a failure never leaves half a clip behind.
    let part = out.with_extension("gif.part");
    let result = (|| {
        let file = File::create(&part).map_err(|e| format!("Could not write {}: {e}", part.display()))?;
        let mut clip = Clip::new(Encoder::new(BufWriter::new(file), width, height, &[]).map_err(|e| e.to_string())?, width)?;
        for (i, ms) in info["ms"].as_array().into_iter().flatten().enumerate() {
            let drawn = chrome.eval(&format!("__clip.draw({i})"))?;
            let pixels = decode(drawn.as_str().unwrap_or_default());
            if pixels.len() != usize::from(width) * usize::from(height) * 4 {
                return Err("Could not draw the clip.".to_string());
            }
            clip.add(pixels, ms.as_u64().unwrap_or(1000))?;
        }
        clip.finish()?;
        std::fs::rename(&part, out).map_err(|e| format!("Could not write {}: {e}", out.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Takes only the data out of a replay. Its page and scripts are never run.
fn read(html: &str, range: Option<(usize, usize)>, credit: bool) -> Result<Value, String> {
    let not_ours = "this is not a tabreel replay.";
    let (_, rest) = html.split_once("<script id=\"data\" type=\"application/json\">").ok_or(not_ours)?;
    let (json, _) = rest.split_once("</script>").ok_or(not_ours)?;
    let mut data: Value = serde_json::from_str(json).map_err(|_| not_ours)?;
    let steps = data["steps"].as_array_mut().filter(|s| !s.is_empty()).ok_or(not_ours)?;
    let total = steps.len();
    let (from, to) = range.unwrap_or((1, total));
    if from < 1 || from > to || to > total {
        return Err(format!("there are only steps 1 to {total}."));
    }
    let keep = ["action", "detail", "error", "url", "before", "after", "target"];
    let steps: Vec<Value> = steps[from - 1..to].iter_mut()
        .map(|s| Value::Object(keep.iter().map(|k| (k.to_string(), s[*k].take())).collect())).collect();
    Ok(json!({"steps": steps, "first": from, "total": total, "credit": credit}))
}

struct Clip {
    encoder: Encoder<BufWriter<File>>,
    width: usize,
    last: Vec<u8>,
    waiting: Option<Frame<'static>>,
    /// Time not yet given to a frame, in ms. GIFs count in hundredths of a second.
    left_ms: u64,
}

impl Clip {
    fn new(mut encoder: Encoder<BufWriter<File>>, width: u16) -> Result<Self, String> {
        encoder.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;
        Ok(Clip { encoder, width: width.into(), last: vec![], waiting: None, left_ms: 0 })
    }

    /// Stores only the rectangle that changed, which keeps clips small.
    fn add(&mut self, pixels: Vec<u8>, ms: u64) -> Result<(), String> {
        let height = pixels.len() / 4 / self.width;
        let area = if self.last.is_empty() { Some((0, 0, self.width, height)) } else { changed(&self.last, &pixels, self.width) };
        if let Some((x, y, w, h)) = area {
            self.flush()?;
            let mut part: Vec<u8> = (y..y + h).flat_map(|row| {
                let start = (row * self.width + x) * 4;
                pixels[start..start + w * 4].iter().copied()
            }).collect();
            let mut frame = Frame::from_rgba_speed(w as u16, h as u16, &mut part, 10);
            (frame.left, frame.top) = (x as u16, y as u16);
            self.waiting = Some(frame);
            self.last = pixels;
        }
        self.left_ms += ms;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        if let Some(mut frame) = self.waiting.take() {
            frame.delay = u16::try_from(self.left_ms / 10).unwrap_or(u16::MAX);
            self.left_ms = 0;
            self.encoder.write_frame(&frame).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), String> {
        self.flush()?;
        let file = self.encoder.into_inner().map_err(|e| e.to_string())?;
        file.into_inner().map(drop).map_err(|e| e.to_string())
    }
}

/// The smallest rectangle (x, y, width, height) holding every pixel that differs.
fn changed(a: &[u8], b: &[u8], width: usize) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut x1, mut y0, mut y1) = (width, 0, usize::MAX, 0);
    for (y, (ra, rb)) in a.chunks_exact(width * 4).zip(b.chunks_exact(width * 4)).enumerate() {
        if ra == rb {
            continue;
        }
        let differs = |x: &usize| ra[x * 4..x * 4 + 4] != rb[x * 4..x * 4 + 4];
        x0 = x0.min((0..width).find(differs)?);
        x1 = x1.max((0..width).rev().find(differs)?);
        y0 = y0.min(y);
        y1 = y;
    }
    (y0 != usize::MAX).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// Base64 to bytes. Only ever reads what our own page wrote with btoa.
fn decode(text: &str) -> Vec<u8> {
    let (mut out, mut bits, mut count) = (Vec::with_capacity(text.len() / 4 * 3), 0u32, 0);
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => break,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_read() {
        assert_eq!(decode("aGk="), b"hi");
        assert_eq!(decode("/+8A"), [0xff, 0xef, 0x00]);
        assert_eq!(decode(""), b"");
    }

    #[test]
    fn only_the_changed_part_is_found() {
        let a = vec![0; 5 * 4 * 4];
        let mut b = a.clone();
        assert_eq!(changed(&a, &b, 5), None);
        b[(5 + 3) * 4] = 9;
        b[(2 * 5 + 1) * 4 + 2] = 9;
        assert_eq!(changed(&a, &b, 5), Some((1, 1, 3, 2)));
    }

    #[test]
    fn steps_are_checked() {
        let html = "<script id=\"data\" type=\"application/json\">{\"steps\":[{\"action\":\"a\"},{\"action\":\"b\"}]}</script>";
        let data = read(html, Some((2, 2)), true).unwrap();
        assert_eq!((data["steps"][0]["action"].as_str(), data["first"].as_u64(), data["total"].as_u64()), (Some("b"), Some(2), Some(2)));
        for bad in [(0, 1), (2, 1), (1, 3)] {
            assert!(read(html, Some(bad), true).is_err());
        }
        assert!(read("<p>hello", None, true).unwrap_err().contains("not a tabreel replay"));
    }
}

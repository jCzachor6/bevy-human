//! Reduces the large frames to the size of the picture and writes them, on a thread of its own.
use super::environment::linear;
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{SyncSender, sync_channel},
    thread::JoinHandle,
};

/// One rendered frame: RGBA bytes in the sRGB space, `scale` times larger than the picture.
#[derive(Clone)]
pub(super) struct Frame {
    pub width: usize,
    pub rgba: Vec<u8>,
}

/// Where the frames go. They wait in a queue. When it is full, a slow encoder slows the stage
/// down, and memory stays bounded.
pub(super) struct Writer {
    frames: Option<SyncSender<Frame>>,
    thread: Option<JoinHandle<Result<(), String>>>,
}

impl Writer {
    /// Write each frame to `path`: a picture for `.png`, else a video with `fps`.
    pub fn new(
        path: PathBuf,
        size: [u32; 2],
        scale: u32,
        fps: u32,
        queue: usize,
    ) -> Result<Self, String> {
        if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        let still = path.extension().is_some_and(|e| e == "png");
        let mut video = (!still).then(|| ffmpeg(&path, size, fps)).transpose()?;
        let (frames, queue) = sync_channel::<Frame>(queue);
        let thread = std::thread::spawn(move || {
            for frame in queue {
                let picture = reduce(&frame, size, scale as usize);
                match &mut video {
                    Some(video) => {
                        let input = video.stdin.as_mut().ok_or("ffmpeg has no input")?;
                        input
                            .write_all(&picture)
                            .map_err(|e| format!("ffmpeg stopped: {e}"))?;
                    }
                    None => image::save_buffer(
                        &path,
                        &picture,
                        size[0],
                        size[1],
                        image::ExtendedColorType::Rgb8,
                    )
                    .map_err(|e| format!("cannot write {}: {e}", path.display()))?,
                }
            }
            if let Some(mut video) = video {
                drop(video.stdin.take());
                let status = video.wait().map_err(|e| e.to_string())?;
                if !status.success() {
                    return Err(format!("ffmpeg failed: {status}"));
                }
            }
            Ok(())
        });
        Ok(Self {
            frames: Some(frames),
            thread: Some(thread),
        })
    }

    /// Queue a frame. An error means that the thread stopped: [`Writer::finish`] tells why.
    pub fn send(&self, frame: Frame) -> bool {
        self.frames.as_ref().is_some_and(|f| f.send(frame).is_ok())
    }

    /// Wait until every frame is written.
    pub fn finish(&mut self) -> Result<(), String> {
        self.frames = None;
        match self.thread.take() {
            Some(thread) => thread.join().map_err(|_| "the writer panicked")?,
            None => Ok(()),
        }
    }
}

fn ffmpeg(path: &Path, size: [u32; 2], fps: u32) -> Result<Child, String> {
    let size = format!("{}x{}", size[0], size[1]);
    let fps = fps.to_string();
    Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "rawvideo"])
        .args(["-pix_fmt", "rgb24", "-s", &size, "-r", &fps, "-i", "-"])
        // Players expect the BT.709 matrix for a video of this size.
        .args(["-vf", "scale=out_color_matrix=bt709:out_range=tv"])
        .args(["-c:v", "libx264", "-preset", "slow", "-crf", "17"])
        .args(["-pix_fmt", "yuv420p", "-colorspace", "bt709"])
        .args(["-color_primaries", "bt709", "-color_trc", "bt709"])
        .args(["-movflags", "+faststart"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("a video needs ffmpeg on the PATH: {e}"))
}

/// The mean light of each block of `scale` by `scale` pixels, as RGB bytes.
fn reduce(frame: &Frame, size: [u32; 2], scale: usize) -> Vec<u8> {
    let table: Vec<f32> = (0..=255).map(linear).collect();
    let [width, height] = size.map(|n| n as usize);
    let share = 1.0 / (scale * scale) as f32;
    let mut picture = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 3];
            for row in y * scale..(y + 1) * scale {
                let start = (row * frame.width + x * scale) * 4;
                for pixel in frame.rgba[start..start + scale * 4].as_chunks::<4>().0 {
                    for (sum, byte) in sum.iter_mut().zip(pixel) {
                        *sum += table[*byte as usize];
                    }
                }
            }
            picture.extend(sum.map(|value| encoded(value * share)));
        }
    }
    picture
}

fn encoded(value: f32) -> u8 {
    let value = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (value * 255.0 + 0.5) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_gives_its_mean_light() {
        // Two blocks of 2 x 2: one black and white, one of a single gray.
        let gray = [90, 120, 200, 255];
        let (black, white) = ([0, 0, 0, 255], [255; 4]);
        let rows = [[black, white, gray, gray], [white, black, gray, gray]];
        let frame = Frame {
            width: 4,
            rgba: rows.as_flattened().as_flattened().to_vec(),
        };
        assert_eq!(reduce(&frame, [2, 1], 2), [188, 188, 188, 90, 120, 200]);
    }
}

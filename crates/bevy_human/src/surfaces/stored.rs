//! Painted images on the disk. To paint a human takes seconds, and to read it takes milliseconds.
//!
//! A file has the images of one surface as the device reads them: all levels, in its block
//! formats. Its name is the digest of all that the images depend on, the versions of this crate
//! and of the runtime of the programs included. So a file is never out of date, and nothing but
//! the size of the folder decides when it goes.
use super::blocks::level_bytes;
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{AstcBlock, AstcChannel, Extent3d, TextureDimension, TextureFormat},
};
use human_core::{ContentDigest, HumanResult};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, SystemTime},
};

/// The begin of each file. A change of the format changes it.
const START: [u8; 8] = *b"BHIMAGE1";
/// The endings of a file and of one that is not complete yet. The cache touches no other files.
const ENDING: &str = "human-images";
const PART: &str = "human-part";
/// The longest note of a file, and the largest side of an image.
const LONGEST_NOTE: usize = 1 << 20;
const LARGEST: u32 = 1 << 15;
/// The formats of the images, by their numbers in a file. New ones go to the end.
const FORMATS: [TextureFormat; 10] = [
    TextureFormat::Rgba8Unorm,
    TextureFormat::Rgba8UnormSrgb,
    TextureFormat::Bc7RgbaUnorm,
    TextureFormat::Bc7RgbaUnormSrgb,
    TextureFormat::Bc5RgUnorm,
    TextureFormat::Bc4RUnorm,
    astc(AstcChannel::Unorm),
    astc(AstcChannel::UnormSrgb),
    TextureFormat::EacRg11Unorm,
    TextureFormat::EacR11Unorm,
];

const fn astc(channel: AstcChannel) -> TextureFormat {
    TextureFormat::Astc {
        block: AstcBlock::B4x4,
        channel,
    }
}

/// Keeps the painted images of humans in a folder, for the next run of the app.
///
/// Insert it as a resource before the first request. A human whose images are all there appears
/// complete at once, without a [simple form](crate::HumanStage) before it.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use bevy_human::HumanDiskCache;
/// // Two gigabytes hold some thirty heroes.
/// App::new().insert_resource(HumanDiskCache::new("cache/humans", 2 << 30));
/// ```
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct HumanDiskCache {
    folder: PathBuf,
    limit: u64,
}

/// An image to keep.
pub(crate) struct Pixels<'a> {
    pub size: Extent3d,
    pub levels: u32,
    pub format: TextureFormat,
    pub bytes: &'a [u8],
}

impl<'a> From<&'a Image> for Pixels<'a> {
    fn from(image: &'a Image) -> Self {
        Self {
            size: image.texture_descriptor.size,
            levels: image.texture_descriptor.mip_level_count,
            format: image.texture_descriptor.format,
            bytes: image.data.as_deref().unwrap_or_default(),
        }
    }
}

/// What a file tells about its images before their bytes.
#[derive(Serialize, Deserialize)]
struct Note<N> {
    /// The name of the file again: a file under another name is not read.
    key: ContentDigest,
    images: Vec<Size>,
    more: N,
}

#[derive(Serialize, Deserialize)]
struct Size {
    width: u32,
    height: u32,
    layers: u32,
    levels: u32,
    format: usize,
}

/// What `make` gives, from the disk where it is there.
pub(crate) fn kept<N: Serialize + DeserializeOwned>(
    disk: Option<&HumanDiskCache>,
    parts: &impl Serialize,
    make: impl FnOnce() -> HumanResult<(N, Vec<Image>)>,
) -> HumanResult<(N, Vec<Image>)> {
    let Some(disk) = disk else {
        return make();
    };
    let key = HumanDiskCache::key(parts)?;
    if let Some(found) = disk.read(key) {
        return Ok(found);
    }
    let (note, images) = make()?;
    disk.write(key, &note, images.iter().map(Pixels::from));
    Ok((note, images))
}

impl HumanDiskCache {
    /// The app makes `folder` with the first human. When its images take more than `limit`
    /// bytes, those that no human needed for the longest time go.
    pub fn new(folder: impl Into<PathBuf>, limit: u64) -> Self {
        Self {
            folder: folder.into(),
            limit,
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The name for images that depend on these parts.
    pub(crate) fn key(parts: &impl Serialize) -> HumanResult<ContentDigest> {
        let versions = (env!("CARGO_PKG_VERSION"), human_face::runtime());
        let text = serde_json::to_vec(&(versions, parts));
        let text = text.map_err(|why| super::error(why.to_string()))?;
        Ok(ContentDigest::of(&text))
    }

    fn path(&self, key: ContentDigest) -> PathBuf {
        self.folder.join(format!("{key}.{ENDING}"))
    }

    pub(crate) fn has(&self, key: ContentDigest) -> bool {
        self.path(key).is_file()
    }

    /// The images of a file and the note about them. A file that is damaged is no file.
    pub(crate) fn read<N: DeserializeOwned>(&self, key: ContentDigest) -> Option<(N, Vec<Image>)> {
        let path = self.path(key);
        let mut file = File::open(&path).ok()?;
        match read(&mut file, key) {
            Ok(found) => {
                // The images that a human needs now are the last ones to go. A folder that nobody
                // may change keeps all of them.
                let file = File::options().append(true).open(&path);
                let _ = file.and_then(|file| file.set_modified(SystemTime::now()));
                Some(found)
            }
            Err(why) => {
                debug!("{} is damaged: {why}", path.display());
                let _ = fs::remove_file(path);
                None
            }
        }
    }

    /// Keep images. An app goes on without the disk where that fails.
    pub(crate) fn write<'a>(
        &self,
        key: ContentDigest,
        more: &impl Serialize,
        images: impl Iterator<Item = Pixels<'a>>,
    ) {
        if let Err(why) = self.try_write(key, more, images) {
            let folder = self.folder.display();
            warn_once!("cannot keep the painted images of humans in {folder}: {why}");
        }
    }

    fn try_write<'a>(
        &self,
        key: ContentDigest,
        more: &impl Serialize,
        images: impl Iterator<Item = Pixels<'a>>,
    ) -> io::Result<()> {
        static PARTS: AtomicU32 = AtomicU32::new(0);
        let images = images.collect::<Vec<_>>();
        let sizes = images.iter().map(|image| {
            let format = FORMATS.iter().position(|known| *known == image.format);
            Ok(Size {
                width: image.size.width,
                height: image.size.height,
                layers: image.size.depth_or_array_layers,
                levels: image.levels,
                format: format.ok_or_else(|| wrong("an image has an unknown format"))?,
            })
        });
        let note = serde_json::to_vec(&Note {
            key,
            images: sizes.collect::<io::Result<_>>()?,
            more,
        })?;
        let parts = std::iter::once(&note[..]).chain(images.iter().map(|image| image.bytes));
        let parts = parts.collect::<Vec<_>>();
        fs::create_dir_all(&self.folder)?;
        // Another worker or another app can write the same images now. The last one stays.
        let part = PARTS.fetch_add(1, Ordering::Relaxed);
        let part = format!("{key}-{}-{part}.{PART}", std::process::id());
        let part = self.folder.join(part);
        let written = File::create(&part).and_then(|mut file| {
            file.write_all(&START)?;
            file.write_all(&checked(&parts).to_le_bytes())?;
            file.write_all(&(note.len() as u32).to_le_bytes())?;
            parts.iter().try_for_each(|bytes| file.write_all(bytes))
        });
        let written = written.and_then(|()| fs::rename(&part, self.path(key)));
        if written.is_err() {
            let _ = fs::remove_file(&part);
        }
        written.and_then(|()| self.trim())
    }

    /// Delete what no human needed for the longest time, until the rest fits.
    fn trim(&self) -> io::Result<()> {
        let now = SystemTime::now();
        let mut files = Vec::new();
        let mut size = 0;
        for entry in fs::read_dir(&self.folder)? {
            let path = entry?.path();
            let ending = path.extension().and_then(|ending| ending.to_str());
            // Another app can delete a file at any time.
            let Ok(data) = fs::metadata(&path) else {
                continue;
            };
            let used = data.modified()?;
            match ending {
                Some(ENDING) => {
                    size += data.len();
                    files.push((used, path, data.len()));
                }
                // An app that ended in the middle of a file leaves it.
                Some(PART) if now.duration_since(used).unwrap_or_default() > ABANDONED => {
                    let _ = fs::remove_file(path);
                }
                _ => {}
            }
        }
        files.sort();
        for (_, path, bytes) in files {
            if size <= self.limit {
                break;
            }
            if fs::remove_file(path).is_ok() {
                size -= bytes;
            }
        }
        Ok(())
    }
}

/// The age at which nobody writes a file anymore.
const ABANDONED: Duration = Duration::from_secs(3600);

fn wrong(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn read<N: DeserializeOwned>(file: &mut File, key: ContentDigest) -> io::Result<(N, Vec<Image>)> {
    let mut left = file.metadata()?.len();
    let mut take = |bytes: usize| {
        left = left
            .checked_sub(bytes as u64)
            .ok_or_else(|| wrong("the file is too short"))?;
        let mut found = Vec::with_capacity(bytes);
        file.take(bytes as u64).read_to_end(&mut found)?;
        match found.len() == bytes {
            true => Ok(found),
            false => Err(wrong("the file is too short")),
        }
    };
    let head = take(START.len() + 12)?;
    let (start, head) = head.split_at(START.len());
    let (sum, length) = head.split_at(8);
    let sum = u64::from_le_bytes(sum.try_into().expect("eight bytes"));
    let length = u32::from_le_bytes(length.try_into().expect("four bytes")) as usize;
    if start != START || length > LONGEST_NOTE {
        return Err(wrong("the file has another format"));
    }
    let text = take(length)?;
    let note = serde_json::from_slice::<Note<N>>(&text)?;
    if note.key != key {
        return Err(wrong("the file has the name of another one"));
    }
    let mut images = Vec::with_capacity(note.images.len());
    for size in &note.images {
        let sides = [size.width, size.height, size.layers];
        let format = FORMATS.get(size.format);
        let format = format.filter(|_| {
            sides.iter().all(|side| (1..=LARGEST).contains(side)) && size.levels <= u32::BITS
        });
        let mut image = Image::new_uninit(
            Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: size.layers,
            },
            TextureDimension::D2,
            *format.ok_or_else(|| wrong("the file has an unknown image"))?,
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.mip_level_count = size.levels;
        let bytes = (0..size.levels).filter_map(|level| level_bytes(&image, level));
        image.data = Some(take(bytes.sum())?);
        images.push(image);
    }
    let parts = images
        .iter()
        .map(|image| image.data.as_deref().unwrap_or_default());
    let parts = std::iter::once(&text[..]).chain(parts).collect::<Vec<_>>();
    match checked(&parts) == sum && left == 0 {
        true => Ok((note.more, images)),
        false => Err(wrong("the bytes of the file have changed")),
    }
}

/// A sum over all bytes. It finds a file that a machine without power could not finish.
fn checked(parts: &[&[u8]]) -> u64 {
    const MIX: u64 = 0x9e37_79b9_7f4a_7c15;
    let mix = |sum: u64, word: u64| (sum ^ word).wrapping_mul(MIX).rotate_left(29);
    parts.iter().fold(MIX, |sum, part| {
        let (words, rest) = part.as_chunks::<8>();
        let words = words.iter().map(|word| u64::from_le_bytes(*word));
        let mut last = [0; 8];
        last[..rest.len()].copy_from_slice(rest);
        let sum = words.fold(sum, mix);
        mix(mix(sum, u64::from_le_bytes(last)), part.len() as u64)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surfaces::blocks::{Blocks, Content, add_levels, compress};

    /// A folder that goes with the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("bevy-human-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            Self(folder)
        }

        fn files(&self) -> Vec<PathBuf> {
            let files = fs::read_dir(&self.0).into_iter().flatten().flatten();
            let mut files = files.map(|file| file.path()).collect::<Vec<_>>();
            files.sort();
            files
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn image(side: u32, content: Content, blocks: Blocks) -> Image {
        let pixels = (0..side * side * 4).map(|i| (i * i / 7) as u8).collect();
        let mut image = Image::new(
            Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            Blocks::None.format(content),
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        );
        add_levels(&mut image, content, 1);
        compress(&mut image, content, blocks, 1);
        image
    }

    fn key(name: &str) -> ContentDigest {
        HumanDiskCache::key(&name).unwrap()
    }

    #[test]
    fn images_come_back_as_they_were() {
        let folder = Folder::new("round");
        let cache = HumanDiskCache::new(folder.0.join("below"), u64::MAX);
        let contents = [
            Content::Color,
            Content::Data,
            Content::Flow,
            Content::Normal,
            Content::Single,
        ];
        for blocks in [Blocks::None, Blocks::Bc, Blocks::Astc] {
            let images = contents.map(|content| image(32, content, blocks));
            let key = key(&format!("{blocks:?}"));
            assert!(!cache.has(key) && cache.read::<String>(key).is_none());
            cache.write(key, &"more", images.iter().map(Pixels::from));
            assert!(cache.has(key));
            let (more, found) = cache.read::<String>(key).unwrap();
            assert_eq!(more, "more");
            for (found, image) in found.iter().zip(&images) {
                assert_eq!(found.data, image.data);
                assert_eq!(found.asset_usage, image.asset_usage);
                let [found, image] = [found, image].map(|image| &image.texture_descriptor);
                assert_eq!(found.size, image.size);
                assert_eq!(found.format, image.format);
                assert_eq!(found.mip_level_count, image.mip_level_count);
            }
        }
    }

    #[test]
    fn a_damaged_file_is_painted_again() {
        let folder = Folder::new("damaged");
        let cache = HumanDiskCache::new(&folder.0, u64::MAX);
        let image = image(16, Content::Color, Blocks::Bc);
        let write = || {
            cache.write(key("a"), &1, [Pixels::from(&image)].into_iter());
            let path = folder.files().pop().unwrap();
            let bytes = fs::read(&path).unwrap();
            assert!(cache.read::<u32>(key("a")).is_some());
            (path, bytes)
        };
        let (path, bytes) = write();
        // Each byte counts, also the length and the name.
        for at in (0..bytes.len()).step_by(37).chain([8, 17, bytes.len() - 1]) {
            let mut other = bytes.clone();
            other[at] ^= 0x10;
            fs::write(&path, other).unwrap();
            assert!(cache.read::<u32>(key("a")).is_none(), "byte {at}");
            assert!(folder.files().is_empty(), "byte {at}");
        }
        for length in [0, 7, 19, 60, bytes.len() - 1] {
            fs::write(&path, &bytes[..length]).unwrap();
            assert!(cache.read::<u32>(key("a")).is_none(), "{length} bytes");
        }
        let longer = [&bytes[..], &[0]].concat();
        fs::write(&path, longer).unwrap();
        assert!(cache.read::<u32>(key("a")).is_none());
        let (path, _) = write();
        fs::rename(path, cache.path(key("b"))).unwrap();
        assert!(cache.read::<u32>(key("b")).is_none());
    }

    #[test]
    fn a_full_folder_loses_what_nobody_used_for_the_longest_time() {
        let folder = Folder::new("full");
        let image = image(16, Content::Color, Blocks::None);
        let cache = HumanDiskCache::new(&folder.0, u64::MAX);
        let old = |name: &str, hours: u64| {
            let path = cache.path(key(name));
            let file = File::options().append(true).open(path).unwrap();
            let time = SystemTime::now() - Duration::from_secs(hours * 3600);
            file.set_modified(time).unwrap();
        };
        for (hours, name) in [(4, "a"), (3, "b"), (2, "c")] {
            cache.write(key(name), &(), [Pixels::from(&image)].into_iter());
            old(name, hours);
        }
        // Reading a file makes it a new one.
        assert!(cache.read::<()>(key("a")).is_some());
        let one = fs::metadata(cache.path(key("a"))).unwrap().len();
        let strange = folder.0.join("strange.txt");
        fs::write(&strange, vec![0; 10 * one as usize]).unwrap();
        // The files differ by some bytes, because each one has its own key in the note.
        let cache = HumanDiskCache::new(&folder.0, 3 * one + one / 2);
        cache.write(key("d"), &(), [Pixels::from(&image)].into_iter());
        let left = ["a", "b", "c", "d"].map(|name| cache.has(key(name)));
        assert_eq!(left, [true, false, true, true]);
        assert!(strange.is_file());
    }
}

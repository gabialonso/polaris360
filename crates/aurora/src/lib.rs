/* =============================================================================================
 * Aurora covers
 * ---------------------------------------------------------------------------------------------
 * Turns an image into the two files Aurora can take a cover from: `GC<TitleID>.asset` and
 * `User/Import/<TitleID>/cover.png`. The asset uses DXT, the default of AuroraAssetEditor.
 * Nothing is overwritten, and a failed write removes only what it created.
 * =========================================================================================== */

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context;
use aurora_asset::{AssetFile, AssetSlot, Compression, encode};
use aurora_image::{ExportFormat, ImageTarget, decode_image, encoder_pixels, fit_to_target};

pub struct CoverFiles {
    pub asset: PathBuf,
    pub import_png: PathBuf,
}

pub fn make_cover(image: &[u8], title_id: u32, out_dir: &Path) -> anyhow::Result<CoverFiles> {
    let pixels = fit_to_target(decode_image(image, None)?, ImageTarget::Cover, true);
    let png = ExportFormat::Png.encode(&pixels)?;
    let mut asset = AssetFile::new();
    let texture = encode(&encoder_pixels(&pixels), Compression::Dxt)?;
    asset.set(AssetSlot::Cover, Some(texture));

    let import_dir = out_dir.join(format!("User/Import/{title_id:08X}"));
    let files = CoverFiles {
        asset: out_dir.join(format!("GC{title_id:08X}.asset")),
        import_png: import_dir.join("cover.png"),
    };
    fs::create_dir_all(&import_dir)
        .with_context(|| format!("could not create {}", import_dir.display()))?;
    write_new(&files.asset, &asset.to_bytes())?;
    if let Err(error) = write_new(&files.import_png, &png) {
        let _ = fs::remove_file(&files.asset);
        return Err(error);
    }
    Ok(files)
}

fn write_new(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut file =
        File::create_new(path).with_context(|| format!("could not create {}", path.display()))?;
    if let Err(error) = file.write_all(bytes) {
        let _ = fs::remove_file(path);
        return Err(error).with_context(|| format!("could not write {}", path.display()));
    }
    Ok(())
}

/* =============================================================================================
 * Tests
 * ---------------------------------------------------------------------------------------------
 * A 300x450 image with one color per quadrant forces a resize and shows whether it is right.
 * =========================================================================================== */

#[cfg(test)]
mod tests {
    use super::*;
    use aurora_asset::{RgbaImage, TextureFormat, decode};
    use image::{ImageFormat, Rgba};
    use std::io::Cursor;

    const TITLE_ID: u32 = 0x00AB_07E6;
    const QUADRANTS: [((u32, u32), [u8; 4]); 4] = [
        ((225, 150), [200, 30, 40, 255]),
        ((675, 150), [30, 180, 60, 255]),
        ((225, 450), [40, 60, 210, 255]),
        ((675, 450), [230, 220, 90, 255]),
    ];

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("polaris-aurora-{}-{name}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn source_png() -> Vec<u8> {
        let image = RgbaImage::from_fn(300, 450, |x, y| {
            Rgba(QUADRANTS[(x / 150 + 2 * (y / 225)) as usize].1)
        });
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    fn assert_cover(image: &RgbaImage) {
        assert_eq!(image.dimensions(), (900, 600));
        for ((x, y), expected) in QUADRANTS {
            let actual = image.get_pixel(x, y).0;
            assert!(
                actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 8),
                "({x},{y}): {actual:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn writes_asset_and_png() {
        let dir = TempDir::new("ok");
        let files = make_cover(&source_png(), TITLE_ID, &dir.0).unwrap();
        assert_eq!(files.asset, dir.0.join("GC00AB07E6.asset"));
        assert_eq!(
            files.import_png,
            dir.0.join("User/Import/00AB07E6/cover.png")
        );

        let asset = AssetFile::parse(&fs::read(&files.asset).unwrap()).unwrap();
        let texture = asset.get(AssetSlot::Cover).unwrap();
        assert_eq!(texture.header.format(), TextureFormat::LinearDxt4);
        assert_cover(&decode(texture).unwrap());

        let png = fs::read(&files.import_png).unwrap();
        let png = image::load_from_memory_with_format(&png, ImageFormat::Png).unwrap();
        assert_cover(&png.into_rgba8());
    }

    #[test]
    fn never_overwrites() {
        let dir = TempDir::new("overwrite");
        let asset = dir.0.join("GC00AB07E6.asset");
        let png = dir.0.join("User/Import/00AB07E6/cover.png");

        fs::write(&asset, b"existing").unwrap();
        assert!(make_cover(&source_png(), TITLE_ID, &dir.0).is_err());
        assert_eq!(fs::read(&asset).unwrap(), b"existing");
        assert!(!png.exists());

        fs::remove_file(&asset).unwrap();
        fs::create_dir_all(png.parent().unwrap()).unwrap();
        fs::write(&png, b"existing").unwrap();
        assert!(make_cover(&source_png(), TITLE_ID, &dir.0).is_err());
        assert_eq!(fs::read(&png).unwrap(), b"existing");
        assert!(!asset.exists(), "a partial .asset must not be left behind");
    }

    #[test]
    fn invalid_image_writes_nothing() {
        let dir = TempDir::new("invalid");
        assert!(make_cover(b"this is not an image", TITLE_ID, &dir.0).is_err());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }
}

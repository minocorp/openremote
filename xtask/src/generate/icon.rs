use std::{collections::BTreeMap, fs, path::Path, path::PathBuf};

use anyhow::{Context, Result, bail};
use resvg::{tiny_skia, usvg};

use super::{Output, json::Json};

const CANVAS: u16 = 1024;
const MAC_INSET: u16 = 100;
const MAC_RADIUS: u16 = 185;
const MAC_POINTS: [u16; 5] = [16, 32, 128, 256, 512];
const WINDOWS_SIZES: [u16; 6] = [16, 24, 32, 48, 64, 256];
const LINUX_SIZES: [u16; 8] = [16, 24, 32, 48, 64, 128, 256, 512];

pub(super) fn apple_catalog() -> Output {
    let contents = Json::object([("info", info())]).to_xcode();
    Output {
        dir: PathBuf::from("apps/apple/Shared/Resources/generated/Assets.xcassets"),
        files: BTreeMap::from([("Contents.json".to_owned(), contents.into_bytes())]),
    }
}

pub(super) fn apple_icon(root: &Path) -> Result<Output> {
    let source = load(root)?;
    let shaped = shaped(&source)?;
    let mut files = BTreeMap::new();
    let mut images = vec![Json::object([
        ("filename", Json::text("ios-1024.png")),
        ("idiom", Json::text("universal")),
        ("platform", Json::text("ios")),
        ("size", Json::text("1024x1024")),
    ])];
    files.insert("ios-1024.png".to_owned(), raster(&source, CANVAS)?);
    for points in MAC_POINTS {
        for scale in [1, 2] {
            let name = format!("mac-{points}@{scale}x.png");
            files.insert(name.clone(), raster(&shaped, points * scale)?);
            images.push(Json::object([
                ("filename", Json::text(&name)),
                ("idiom", Json::text("mac")),
                ("scale", Json::text(&format!("{scale}x"))),
                ("size", Json::text(&format!("{points}x{points}"))),
            ]));
        }
    }
    let contents = Json::object([("images", Json::Array(images)), ("info", info())]).to_xcode();
    files.insert("Contents.json".to_owned(), contents.into_bytes());
    Ok(Output {
        dir: PathBuf::from("apps/apple/Shared/Resources/generated/Assets.xcassets/AppIcon.appiconset"),
        files,
    })
}

pub(super) fn windows(root: &Path) -> Result<Output> {
    let shaped = shaped(&load(root)?)?;
    let images = WINDOWS_SIZES
        .iter()
        .map(|size| Ok((*size, raster(&shaped, *size)?)))
        .collect::<Result<Vec<_>>>()?;
    Ok(Output {
        dir: PathBuf::from("apps/windows/App/generated"),
        files: BTreeMap::from([("OpenRemote.ico".to_owned(), ico(&images)?)]),
    })
}

pub(super) fn linux(root: &Path) -> Result<Output> {
    let shaped = shaped(&load(root)?)?;
    let mut files = BTreeMap::from([("openremote.svg".to_owned(), shaped.clone().into_bytes())]);
    for size in LINUX_SIZES {
        files.insert(format!("openremote-{size}.png"), raster(&shaped, size)?);
    }
    Ok(Output {
        dir: PathBuf::from("apps/linux/packaging/generated"),
        files,
    })
}

fn info() -> Json {
    Json::object([("author", Json::text("xcode")), ("version", Json::Number(1))])
}

fn load(root: &Path) -> Result<String> {
    let path = root.join("design/icon/icon.svg");
    let svg = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let size = tree(&svg)?.size();
    if (size.width(), size.height()) != (f32::from(CANVAS), f32::from(CANVAS)) {
        bail!("{} must be {CANVAS}×{CANVAS}", path.display());
    }
    Ok(svg)
}

fn shaped(svg: &str) -> Result<String> {
    let open = svg.find("<svg").context("icon has no <svg> element")?;
    let start = open
        + svg[open..]
            .find('>')
            .context("icon <svg> element is not closed")?
        + 1;
    let end = svg.rfind("</svg>").context("icon has no </svg>")?;
    let body = svg[start..end].trim();
    let side = CANVAS - 2 * MAC_INSET;
    let scale = f32::from(side) / f32::from(CANVAS);
    Ok(format!(
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{canvas}\" height=\"{canvas}\" viewBox=\"0 0 {canvas} {canvas}\">\n",
            "  <defs><clipPath id=\"shape\"><rect x=\"{inset}\" y=\"{inset}\" width=\"{side}\" height=\"{side}\" rx=\"{radius}\"/></clipPath></defs>\n",
            "  <g clip-path=\"url(#shape)\"><g transform=\"translate({inset} {inset}) scale({scale})\">\n{body}\n  </g></g>\n",
            "</svg>\n"
        ),
        canvas = CANVAS,
        inset = MAC_INSET,
        side = side,
        radius = MAC_RADIUS,
        scale = scale,
        body = body,
    ))
}

fn tree(svg: &str) -> Result<usvg::Tree> {
    usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .context("parsing the icon SVG")
}

fn raster(svg: &str, size: u16) -> Result<Vec<u8>> {
    let tree = tree(svg)?;
    let mut pixmap = tiny_skia::Pixmap::new(u32::from(size), u32::from(size)).context("empty icon size")?;
    let scale = f32::from(size) / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    png(&pixmap)
}

fn png(pixmap: &tiny_skia::Pixmap) -> Result<Vec<u8>> {
    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, pixmap.width(), pixmap.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgba)?;
    writer.finish()?;
    Ok(data)
}

fn ico(images: &[(u16, Vec<u8>)]) -> Result<Vec<u8>> {
    let count = u16::try_from(images.len())?;
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * u32::from(count);
    for (size, data) in images {
        let edge = u8::try_from(*size).unwrap_or(0);
        let length = u32::try_from(data.len())?;
        out.extend_from_slice(&[edge, edge, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += length;
    }
    for (_, data) in images {
        out.extend_from_slice(data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{ico, raster, shaped};

    const SQUARE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1024\" height=\"1024\" viewBox=\"0 0 1024 1024\"><rect width=\"1024\" height=\"1024\" fill=\"#0A84FF\"/></svg>";

    fn decode(data: &[u8]) -> (png::OutputInfo, Vec<u8>) {
        let mut reader = png::Decoder::new(std::io::Cursor::new(data)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        (info, pixels)
    }

    #[test]
    fn rasters_have_the_requested_size() {
        let (info, _) = decode(&raster(SQUARE, 32).unwrap());
        assert_eq!((info.width, info.height), (32, 32));
    }

    #[test]
    fn the_full_bleed_icon_reaches_the_corners() {
        let (_, pixels) = decode(&raster(SQUARE, 16).unwrap());
        assert_eq!(&pixels[..4], &[0x0A, 0x84, 0xFF, 0xFF]);
    }

    #[test]
    fn the_shaped_icon_leaves_transparent_corners_and_an_opaque_middle() {
        let (_, pixels) = decode(&raster(&shaped(SQUARE).unwrap(), 64).unwrap());
        assert_eq!(pixels[3], 0);
        let middle = (32 * 64 + 32) * 4;
        assert_eq!(&pixels[middle..middle + 4], &[0x0A, 0x84, 0xFF, 0xFF]);
    }

    #[test]
    fn icon_files_list_every_image_and_point_at_its_data() {
        let images = vec![(16, vec![1, 2, 3]), (256, vec![4, 5])];
        let file = ico(&images).unwrap();
        assert_eq!(&file[..6], &[0, 0, 1, 0, 2, 0]);
        assert_eq!(file[6], 16);
        assert_eq!(file[22], 0);
        assert_eq!(u32::from_le_bytes([file[18], file[19], file[20], file[21]]), 38);
        assert_eq!(u32::from_le_bytes([file[34], file[35], file[36], file[37]]), 41);
        assert_eq!(&file[38..], &[1, 2, 3, 4, 5]);
    }
}

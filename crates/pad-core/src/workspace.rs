use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use url::Url;

pub const MAX_ATTACHMENTS: usize = 8;
const TEXT_LIMIT: u64 = 256 * 1024;
const IMAGE_LIMIT: u64 = 5 * 1024 * 1024;
const DIFF_LIMIT: u64 = 96 * 1024;

pub struct Attachment {
    pub path: PathBuf,
    pub name: String,
    #[allow(dead_code)]
    pub size: usize,
    pub content: Value,
}

impl Attachment {
    pub fn read(path: PathBuf) -> Result<Self, String> {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let result = (|| {
            let mime = match path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "png" => Some("image/png"),
                "jpg" | "jpeg" => Some("image/jpeg"),
                "webp" => Some("image/webp"),
                "gif" => Some("image/gif"),
                _ => None,
            };
            let limit = if mime.is_some() {
                IMAGE_LIMIT
            } else {
                TEXT_LIMIT
            };
            let file = File::open(&path)?;
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("Choose a regular file."));
            }
            let mut bytes = Vec::new();
            file.take(limit + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > limit {
                return Err(io::Error::other(if mime.is_some() {
                    "Images must be 5 MB or smaller."
                } else {
                    "Text files must be 256 KB or smaller."
                }));
            }
            let uri = Url::from_file_path(&path)
                .map_err(|_| io::Error::other("This file path is unsupported."))?
                .to_string();
            let size = bytes.len();
            let content = if let Some(mime) = mime {
                json!({"type":"image","uri":uri,"mimeType":mime,"data":STANDARD.encode(bytes)})
            } else {
                let text = String::from_utf8(bytes)
                    .ok()
                    .filter(|text| !text.contains('\0'))
                    .ok_or_else(|| io::Error::other("Choose a UTF-8 text file or an image."))?;
                json!({"type":"resource","resource":{"uri":uri,"mimeType":"text/plain","text":text}})
            };
            Ok((size, content))
        })();
        result
            .map(|(size, content)| Self {
                path,
                name: name.clone(),
                size,
                content,
            })
            .map_err(|error: io::Error| format!("{name} · {error}"))
    }

    /// Creates an image [`Attachment`] directly from clipboard bytes (PNG/JPEG/WEBP/GIF, BMP, or Win32 `CF_DIB`).
    pub fn from_image_bytes(name: String, bytes: Vec<u8>) -> Result<Self, String> {
        static CLIPBOARD_SEQ: AtomicU64 = AtomicU64::new(1);

        if bytes.is_empty() {
            return Err("Clipboard image is empty.".into());
        }
        if bytes.len() as u64 > IMAGE_LIMIT {
            return Err("Images must be 5 MB or smaller.".into());
        }

        let (mime, ext, final_bytes) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            ("image/png", "png", bytes)
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            ("image/jpeg", "jpg", bytes)
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            ("image/webp", "webp", bytes)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            ("image/gif", "gif", bytes)
        } else if bytes.starts_with(b"BM") && bytes.len() >= 54 {
            let off = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]) as usize;
            let dib = &bytes[14..];
            let png = dib_to_png(dib, off.saturating_sub(14))?;
            if png.len() as u64 > IMAGE_LIMIT {
                return Err("Converted PNG exceeds 5 MB limit.".into());
            }
            ("image/png", "png", png)
        } else if bytes.len() >= 40
            && matches!(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]), 40 | 52 | 56 | 108 | 124)
        {
            let hdr_size = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
            let png = dib_to_png(&bytes, hdr_size)?;
            if png.len() as u64 > IMAGE_LIMIT {
                return Err("Converted PNG exceeds 5 MB limit.".into());
            }
            ("image/png", "png", png)
        } else {
            return Err("Unsupported clipboard image format.".into());
        };

        let seq = CLIPBOARD_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join("prime-agent-desktop").join("clipboard");
        let _ = fs::create_dir_all(&dir);
        let stem = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("pasted-image");
        let display_name = if name.contains('.') {
            format!("{stem}.{ext}")
        } else {
            format!("{name}.{ext}")
        };
        let temp_path = dir.join(format!("{}-{}-{seq}.{ext}", std::process::id(), stem));
        let mut f = File::create(&temp_path).map_err(|e| format!("Could not stage clipboard image: {e}"))?;
        f.write_all(&final_bytes)
            .map_err(|e| format!("Could not write clipboard image: {e}"))?;
        let uri = Url::from_file_path(&temp_path)
            .map(|u| u.to_string())
            .unwrap_or_else(|_| format!("file:///{display_name}"));
        let size = final_bytes.len();
        let content = json!({
            "type": "image",
            "uri": uri,
            "mimeType": mime,
            "data": STANDARD.encode(final_bytes),
        });
        Ok(Self {
            path: temp_path,
            name: display_name,
            size,
            content,
        })
    }
}

/// Converts a Windows DIB (or stripped BMP body) with 24-bit BGR / 32-bit BGRA pixels into a valid PNG.
fn dib_to_png(dib: &[u8], pixel_offset: usize) -> Result<Vec<u8>, String> {
    if dib.len() < 40 {
        return Err("Clipboard bitmap header too small.".into());
    }
    let header_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
    if header_size < 40 || dib.len() < header_size {
        return Err("Invalid clipboard bitmap header.".into());
    }
    let width_i = i32::from_le_bytes([dib[4], dib[5], dib[6], dib[7]]);
    let height_i = i32::from_le_bytes([dib[8], dib[9], dib[10], dib[11]]);
    let planes = u16::from_le_bytes([dib[12], dib[13]]);
    let bpp = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);

    if width_i <= 0 || height_i == 0 || planes != 1 || !matches!(bpp, 24 | 32) {
        return Err(format!("Unsupported bitmap layout ({width_i}x{height_i}, {bpp}bpp)."));
    }
    if !matches!(compression, 0 | 3) {
        return Err("Unsupported compressed clipboard bitmap.".into());
    }
    let width = width_i as usize;
    let top_down = height_i < 0;
    let height = height_i.unsigned_abs() as usize;
    if width > 16384 || height > 16384 {
        return Err("Clipboard image dimensions too large.".into());
    }

    let extra_masks = if compression == 3 && header_size == 40 { 12 } else { 0 };
    let data_start = pixel_offset.max(header_size + extra_masks);
    let row_bytes = (width * (bpp as usize)) / 8;
    let stride = (row_bytes + 3) & !3;
    let needed = data_start
        .checked_add(stride.checked_mul(height).ok_or("Bitmap overflow")?)
        .ok_or("Bitmap size overflow")?;
    if dib.len() < needed {
        return Err("Truncated clipboard bitmap pixel data.".into());
    }
    let pixels = &dib[data_start..];
    let mut raw = Vec::with_capacity(height * (1 + width * 4));
    for y in 0..height {
        let src_y = if top_down { y } else { height - 1 - y };
        let row = &pixels[src_y * stride..src_y * stride + row_bytes];
        raw.push(0); // PNG filter type 0 (None)
        if bpp == 32 {
            let mut has_alpha = false;
            for px in row.chunks_exact(4) {
                if px[3] != 0 {
                    has_alpha = true;
                    break;
                }
            }
            for px in row.chunks_exact(4) {
                raw.extend_from_slice(&[px[2], px[1], px[0], if has_alpha { px[3] } else { 255 }]);
            }
        } else {
            for px in row.chunks_exact(3) {
                raw.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
    }
    Ok(encode_rgba_png(width as u32, height as u32, &raw))
}

fn encode_rgba_png(width: u32, height: u32, scanlines: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(scanlines.len() + 128);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    push_png_chunk(&mut out, b"IHDR", &ihdr);

    // zlib header (CM=8, CINFO=7 => 0x78, FCHECK=0x01) + stored DEFLATE blocks + Adler32
    let mut zlib = Vec::with_capacity(scanlines.len() + (scanlines.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78);
    zlib.push(0x01);
    let chunks: Vec<&[u8]> = scanlines.chunks(65535).collect();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        zlib.push(u8::from(is_last));
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(scanlines).to_be_bytes());
    push_png_chunk(&mut out, b"IDAT", &zlib);
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in data {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

#[derive(Clone, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub status: String,
    source: Option<PathBuf>,
}

pub struct Changes {
    root: PathBuf,
    pub files: Vec<Change>,
}

impl Changes {
    pub fn read(workspace: &Path) -> Result<Self, String> {
        let root = output(git(workspace).args(["rev-parse", "--show-toplevel"]))?;
        let root = PathBuf::from(root.trim_end_matches(['\r', '\n']));
        let status = output(git(&root).args([
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignore-submodules=dirty",
        ]))?;
        Ok(Self {
            root,
            files: parse_status(&status),
        })
    }

    pub fn diff(&self, change: &Change) -> Result<String, String> {
        if change.status == "??" {
            let file = File::open(self.root.join(&change.path)).map_err(|err| err.to_string())?;
            let mut bytes = Vec::new();
            file.take(DIFF_LIMIT + 1)
                .read_to_end(&mut bytes)
                .map_err(|err| err.to_string())?;
            if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
                return Ok("Binary file".into());
            }
            let truncated = bytes.len() as u64 > DIFF_LIMIT;
            let text = String::from_utf8_lossy(&bytes);
            let mut diff = format!("+++ {}\n", change.path.display());
            for line in text.lines() {
                diff.push('+');
                diff.push_str(line);
                diff.push('\n');
                if diff.len() as u64 > DIFF_LIMIT {
                    break;
                }
            }
            if truncated {
                diff.push_str("… Preview limit reached");
            }
            return Ok(diff);
        }
        let args = ["diff", "--no-ext-diff", "--no-textconv", "--no-color"];
        let mut patches = Vec::new();
        for staged in [true, false] {
            let mut command = git(&self.root);
            command.args(args);
            if staged {
                command.arg("--cached");
            }
            command.arg("--").arg(&change.path);
            if let Some(source) = &change.source {
                command.arg(source);
            }
            let diff = preview(&mut command)?;
            if !diff.is_empty() {
                patches.push(format!(
                    "{}\n{diff}",
                    if staged { "Staged" } else { "Working tree" }
                ));
            }
        }
        Ok(patches.join("\n"))
    }
}

pub(crate) fn git(root: &Path) -> Command {
    let mut command = Command::new(git_executable());
    command
        .current_dir(root)
        .arg("--literal-pathspecs")
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

pub(crate) fn git_executable() -> PathBuf {
    if !cfg!(windows) {
        return "git".into();
    }
    let path = env::var_os("PATH").unwrap_or_default();
    let installed = [
        ("ProgramFiles", "Git/cmd/git.exe"),
        ("ProgramW6432", "Git/cmd/git.exe"),
        ("LOCALAPPDATA", "Programs/Git/cmd/git.exe"),
    ];
    env::split_paths(&path)
        .map(|dir| dir.join("git.exe"))
        .chain(installed.into_iter().filter_map(|(variable, relative)| {
            env::var_os(variable).map(|dir| PathBuf::from(dir).join(relative))
        }))
        .find(|file| file.is_file())
        .unwrap_or_else(|| "git.exe".into())
}

fn output(command: &mut Command) -> Result<String, String> {
    let result = command.output().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            "Git is unavailable or the workspace folder no longer exists.".into()
        } else {
            error.to_string()
        }
    })?;
    if result.status.success() {
        String::from_utf8(result.stdout)
            .map_err(|_| "Git returned an unsupported path encoding.".into())
    } else {
        let error = String::from_utf8_lossy(&result.stderr);
        Err(if error.contains("not a git repository") {
            "This folder is outside a Git repository.".into()
        } else {
            error.trim().into()
        })
    }
}

fn preview(command: &mut Command) -> Result<String, String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("piped stdout")
        .take(DIFF_LIMIT + 1)
        .read_to_end(&mut bytes);
    let truncated = bytes.len() as u64 > DIFF_LIMIT;
    if truncated || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    read.map_err(|error| error.to_string())?;
    if truncated {
        bytes.truncate(DIFF_LIMIT as usize);
        return Ok(format!(
            "{}\n… Preview limit reached",
            String::from_utf8_lossy(&bytes)
        ));
    }
    if !status.success() {
        return Err("Git could not read the patch.".into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn parse_status(status: &str) -> Vec<Change> {
    let mut entries = status.split_terminator('\0');
    let mut files = Vec::new();
    while let Some(entry) = entries.next() {
        let Some((status, path)) = entry.get(..2).zip(entry.get(3..)) else {
            continue;
        };
        let source = if status.contains(['R', 'C']) {
            entries.next().map(PathBuf::from)
        } else {
            None
        };
        files.push(Change {
            path: path.into(),
            status: status.into(),
            source,
        });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_preserves_rename_and_literal_paths() {
        let changes = parse_status("R  new name.rs\0old name.rs\0?? [notes].txt\0 M src/app.rs\0");
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].path, Path::new("new name.rs"));
        assert_eq!(changes[0].source.as_deref(), Some(Path::new("old name.rs")));
        assert_eq!(changes[1].path, Path::new("[notes].txt"));
        assert_eq!(changes[2].status, " M");
    }

    #[test]
    fn converts_bmp_and_dib_bytes_to_valid_png_attachment() {
        // Minimal 2x1 24-bit bottom-up BMP (stride padded to 4 bytes => 8 bytes/row)
        let mut bmp = Vec::new();
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(54u32 + 8).to_le_bytes()); // file size
        bmp.extend_from_slice(&0u32.to_le_bytes()); // reserved
        bmp.extend_from_slice(&54u32.to_le_bytes()); // pixel offset
        bmp.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER
        bmp.extend_from_slice(&2i32.to_le_bytes()); // width
        bmp.extend_from_slice(&1i32.to_le_bytes()); // height
        bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&24u16.to_le_bytes()); // bpp
        bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        bmp.extend_from_slice(&8u32.to_le_bytes()); // image size
        bmp.extend_from_slice(&[0u8; 16]);
        bmp.extend_from_slice(&[0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x00, 0x00]); // 2 BGR pixels + padding

        let att = Attachment::from_image_bytes("screenshot".into(), bmp).expect("BMP converts to PNG");
        assert_eq!(att.content["mimeType"], "image/png");
        assert!(att.name.ends_with(".png"));
        let raw_png = fs::read(&att.path).unwrap();
        assert!(raw_png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let _ = fs::remove_file(&att.path);
    }
}

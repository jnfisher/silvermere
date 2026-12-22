//! A PKZIP reader for the distribution zips (T-107).
//!
//! The MBBSEmu package (`WCCMMUD_1.11p_DOS_MBBSEmu_v2.zip`) and the archives inside it
//! (`WCCHSE.ZIP` and the other description files `WCCMISC.BAT` unpacks) hold only stored
//! (method 0) and deflated (method 8) members. This reads the central directory, inflates
//! each member with `miniz_oxide`, refuses a stored member whose packed and unpacked sizes
//! disagree, and checks its CRC-32; anything else (encryption, other methods, ZIP64,
//! multi-disk archives) is refused with [`ZipError`].

use std::path::{Path, PathBuf};

/// End of central directory record.
const EOCD: u32 = 0x0605_4b50;
/// Central directory file header.
const CENTRAL: u32 = 0x0201_4b50;
/// Local file header.
const LOCAL: u32 = 0x0403_4b50;

/// What can be wrong with an archive.
#[derive(Debug, thiserror::Error)]
pub enum ZipError {
    /// Not a zip, or a damaged one.
    #[error("{name}: not a readable zip archive: {reason}")]
    Format {
        /// The archive.
        name: String,
        /// What was wrong.
        reason: String,
    },
    /// A member this reader does not unpack.
    #[error("{name}: {member}: {reason}")]
    Unsupported {
        /// The archive.
        name: String,
        /// The member.
        member: String,
        /// Why.
        reason: String,
    },
    /// Writing an unpacked member failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file being written.
        path: PathBuf,
        /// The error.
        source: std::io::Error,
    },
}

/// One member of an archive.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The member's name as stored (DOS archives: upper case, no directories).
    pub name: String,
    method: u16,
    flags: u16,
    crc: u32,
    compressed: usize,
    size: usize,
    local_offset: usize,
}

impl Entry {
    /// Whether this is a directory entry.
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }

    /// The name without any directory part.
    pub fn file_name(&self) -> &str {
        self.name.rsplit(['/', '\\']).next().unwrap_or(&self.name)
    }

    /// The uncompressed size the central directory declares for the member.
    pub fn size(&self) -> usize {
        self.size
    }
}

/// An archive in memory.
pub struct Archive<'a> {
    name: String,
    bytes: &'a [u8],
    entries: Vec<Entry>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl<'a> Archive<'a> {
    /// Reads the central directory of `bytes`; `name` is used in errors.
    pub fn new(name: impl Into<String>, bytes: &'a [u8]) -> Result<Self, ZipError> {
        let name = name.into();
        let bad = |reason: &str| ZipError::Format {
            name: name.clone(),
            reason: reason.to_string(),
        };
        // The EOCD is 22 bytes plus a comment of at most 65,535.
        let low = bytes.len().saturating_sub(22 + 0xFFFF);
        let eocd = (low..=bytes.len().saturating_sub(22))
            .rev()
            .find(|&at| u32_at(bytes, at) == Some(EOCD))
            .ok_or_else(|| bad("no end of central directory record"))?;
        let field = |off: usize| u16_at(bytes, eocd + off).ok_or_else(|| bad("short EOCD"));
        if field(4)? != 0 || field(6)? != 0 {
            return Err(bad("multi-disk archives are not supported"));
        }
        let count = usize::from(field(10)?);
        let cd_offset = u32_at(bytes, eocd + 16).ok_or_else(|| bad("short EOCD"))? as usize;
        if cd_offset == 0xFFFF_FFFF {
            return Err(bad("ZIP64 archives are not supported"));
        }
        let mut entries = Vec::with_capacity(count);
        let mut at = cd_offset;
        for _ in 0..count {
            if u32_at(bytes, at) != Some(CENTRAL) {
                return Err(bad("central directory entry signature missing"));
            }
            let h = |off: usize| u16_at(bytes, at + off).ok_or_else(|| bad("short entry"));
            let w = |off: usize| u32_at(bytes, at + off).ok_or_else(|| bad("short entry"));
            let (name_len, extra_len, comment_len) = (
                usize::from(h(28)?),
                usize::from(h(30)?),
                usize::from(h(32)?),
            );
            let raw = bytes
                .get(at + 46..at + 46 + name_len)
                .ok_or_else(|| bad("entry name past the end"))?;
            entries.push(Entry {
                // CP437 names; the DOS archives' names are ASCII
                name: raw.iter().map(|&b| char::from(b)).collect(),
                flags: h(8)?,
                method: h(10)?,
                crc: w(16)?,
                compressed: w(20)? as usize,
                size: w(24)? as usize,
                local_offset: w(42)? as usize,
            });
            at += 46 + name_len + extra_len + comment_len;
        }
        Ok(Self {
            name,
            bytes,
            entries,
        })
    }

    /// Every member, in central-directory order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The member named `name`, any case (DOS names).
    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.file_name().eq_ignore_ascii_case(name))
    }

    /// A member's bytes, inflated and checked against its CRC-32.
    pub fn read(&self, e: &Entry) -> Result<Vec<u8>, ZipError> {
        let unsupported = |reason: String| ZipError::Unsupported {
            name: self.name.clone(),
            member: e.name.clone(),
            reason,
        };
        if e.flags & 1 != 0 {
            return Err(unsupported("encrypted".into()));
        }
        let at = e.local_offset;
        if u32_at(self.bytes, at) != Some(LOCAL) {
            return Err(unsupported("local header signature missing".into()));
        }
        if e.method == 0 && e.compressed != e.size {
            return Err(unsupported(format!(
                "stored member is {} bytes packed, the directory says {} unpacked",
                e.compressed, e.size
            )));
        }
        let name_len = usize::from(u16_at(self.bytes, at + 26).unwrap_or(0));
        let extra_len = usize::from(u16_at(self.bytes, at + 28).unwrap_or(0));
        let start = at + 30 + name_len + extra_len;
        let data = self
            .bytes
            .get(start..start + e.compressed)
            .ok_or_else(|| unsupported("data past the end of the archive".into()))?;
        let out = match e.method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, e.size)
                .map_err(|err| unsupported(format!("inflate: {err:?}")))?,
            m => return Err(unsupported(format!("compression method {m}"))),
        };
        if out.len() != e.size {
            return Err(unsupported(format!(
                "{} bytes unpacked, the directory says {}",
                out.len(),
                e.size
            )));
        }
        if crc32(&out) != e.crc {
            return Err(unsupported("CRC-32 mismatch".into()));
        }
        Ok(out)
    }

    /// Writes every file member into `dir` (flat, by its file name), which is created.
    pub fn unpack_to(&self, dir: &Path) -> Result<usize, ZipError> {
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| ZipError::Io { path, source }
        };
        std::fs::create_dir_all(dir).map_err(io(dir))?;
        let mut n = 0;
        for e in self.entries.iter().filter(|e| !e.is_dir()) {
            let path = dir.join(e.file_name());
            std::fs::write(&path, self.read(e)?).map_err(io(&path))?;
            n += 1;
        }
        Ok(n)
    }
}

/// A zip of `files` (name, bytes), deflated: what `silvermere mod apply` sends a running
/// server for a folder of packs. No zip64: each file and the whole under 4 GiB.
pub fn write(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    for (name, data) in files {
        let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
        let crc = crc32(data);
        let offset = out.len() as u32;
        let n = name.as_bytes();
        le32(&mut out, LOCAL);
        le16(&mut out, 20); // version needed
        le16(&mut out, 0x0800); // flags: UTF-8 names
        le16(&mut out, 8); // deflate
        le32(&mut out, 0); // DOS time and date
        le32(&mut out, crc);
        le32(&mut out, packed.len() as u32);
        le32(&mut out, data.len() as u32);
        le16(&mut out, n.len() as u16);
        le16(&mut out, 0);
        out.extend_from_slice(n);
        out.extend_from_slice(&packed);
        le32(&mut central, 0x0201_4b50);
        le16(&mut central, 20); // made by
        le16(&mut central, 20);
        le16(&mut central, 0x0800);
        le16(&mut central, 8);
        le32(&mut central, 0);
        le32(&mut central, crc);
        le32(&mut central, packed.len() as u32);
        le32(&mut central, data.len() as u32);
        le16(&mut central, n.len() as u16);
        le16(&mut central, 0); // extra
        le16(&mut central, 0); // comment
        le16(&mut central, 0); // disk
        le16(&mut central, 0); // internal attributes
        le32(&mut central, 0); // external attributes
        le32(&mut central, offset);
        central.extend_from_slice(n);
    }
    let at = out.len() as u32;
    let size = central.len() as u32;
    out.extend_from_slice(&central);
    le32(&mut out, 0x0605_4b50);
    le32(&mut out, 0); // disks
    le16(&mut out, files.len() as u16);
    le16(&mut out, files.len() as u16);
    le32(&mut out, size);
    le32(&mut out, at);
    le16(&mut out, 0);
    out
}

/// CRC-32 (IEEE, reflected), as PKZIP stores it.
pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            (0..8).fold(i as u32, |c, _| {
                if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                }
            })
        })
    });
    !data.iter().fold(!0u32, |c, &b| {
        table[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zip of stored (method 0) members with matching packed/unpacked sizes and CRCs.
    fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        let le16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
        let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
        for (name, data) in files {
            let crc = crc32(data);
            let offset = out.len() as u32;
            let n = name.as_bytes();
            le32(&mut out, LOCAL);
            le16(&mut out, 20);
            le16(&mut out, 0x0800);
            le16(&mut out, 0); // stored
            le32(&mut out, 0);
            le32(&mut out, crc);
            le32(&mut out, data.len() as u32);
            le32(&mut out, data.len() as u32);
            le16(&mut out, n.len() as u16);
            le16(&mut out, 0);
            out.extend_from_slice(n);
            out.extend_from_slice(data);
            le32(&mut central, CENTRAL);
            le16(&mut central, 20);
            le16(&mut central, 20);
            le16(&mut central, 0x0800);
            le16(&mut central, 0);
            le32(&mut central, 0);
            le32(&mut central, crc);
            le32(&mut central, data.len() as u32);
            le32(&mut central, data.len() as u32);
            le16(&mut central, n.len() as u16);
            le16(&mut central, 0);
            le16(&mut central, 0);
            le16(&mut central, 0);
            le16(&mut central, 0);
            le32(&mut central, 0);
            le32(&mut central, offset);
            central.extend_from_slice(n);
        }
        let at = out.len() as u32;
        let size = central.len() as u32;
        out.extend_from_slice(&central);
        le32(&mut out, EOCD);
        le32(&mut out, 0);
        le16(&mut out, files.len() as u16);
        le16(&mut out, files.len() as u16);
        le32(&mut out, size);
        le32(&mut out, at);
        le16(&mut out, 0);
        out
    }

    /// Patch the central directory's declared uncompressed size for `name`.
    fn patch_central_size(zip: &mut [u8], name: &str, size: u32) {
        let eocd = zip
            .windows(4)
            .rposition(|w| w == EOCD.to_le_bytes())
            .expect("EOCD");
        let count = u16_at(zip, eocd + 10).unwrap() as usize;
        let mut at = u32_at(zip, eocd + 16).unwrap() as usize;
        for _ in 0..count {
            if u32_at(zip, at) != Some(CENTRAL) {
                panic!("central directory signature");
            }
            let name_len = usize::from(u16_at(zip, at + 28).unwrap());
            let extra_len = usize::from(u16_at(zip, at + 30).unwrap());
            let comment_len = usize::from(u16_at(zip, at + 32).unwrap());
            if &zip[at + 46..at + 46 + name_len] == name.as_bytes() {
                zip[at + 24..at + 28].copy_from_slice(&size.to_le_bytes());
                return;
            }
            at += 46 + name_len + extra_len + comment_len;
        }
        panic!("entry {name} not found");
    }

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn stored_member_reads_back() {
        let zip = stored_zip(&[("readme.txt", b"stored bytes")]);
        let a = Archive::new("t.zip", &zip).unwrap();
        let e = &a.entries()[0];
        assert_eq!(e.size(), 12);
        assert_eq!(&a.read(e).unwrap(), b"stored bytes");
    }

    #[test]
    fn stored_member_with_mismatched_sizes_is_refused() {
        let mut zip = stored_zip(&[("readme.txt", b"stored bytes")]);
        patch_central_size(&mut zip, "readme.txt", 99);
        let a = Archive::new("t.zip", &zip).unwrap();
        let err = a.read(&a.entries()[0]).unwrap_err();
        match err {
            ZipError::Unsupported { member, reason, .. } => {
                assert_eq!(member, "readme.txt");
                assert!(reason.contains("stored member"), "{reason}");
                assert!(reason.contains("12") && reason.contains("99"), "{reason}");
            }
            other => panic!("expected an unsupported size mismatch, got {other:?}"),
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        let files = vec![
            ("a/One.mdb".to_string(), vec![7u8; 5000]),
            ("readme.txt".to_string(), b"hello".to_vec()),
        ];
        let zip = write(&files);
        let a = Archive::new("t.zip", &zip).unwrap();
        let names: Vec<&str> = a.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["a/One.mdb", "readme.txt"]);
        for (e, (_, data)) in a.entries().iter().zip(&files) {
            assert_eq!(&a.read(e).unwrap(), data);
        }
    }

    #[test]
    fn not_a_zip() {
        assert!(matches!(
            Archive::new("x", b"hello"),
            Err(ZipError::Format { .. })
        ));
    }
}

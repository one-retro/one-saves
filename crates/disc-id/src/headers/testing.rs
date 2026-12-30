//! What every disc header's tests check, in one place: the round trip, on headers built by hand and
//! on random bytes, and a medium against its kind's schema.
//!
//! A copy of `rom-id`'s helpers, which are private to it, so a disc's header is held to the same
//! standard as a cartridge's. Each module's tests call [`read_back`] on each header they build,
//! [`round_trips`] with a maker of random files, and, with the `medium` feature, [`conforms`] on
//! each medium they produce.

use std::fmt::Debug;

use super::HeaderReader;

/// Reads `file` as `H`, which it has to be, and checks the round trip: the bytes the header gives
/// back are the ones at its offset.
#[track_caller]
pub(crate) fn read_back<H: HeaderReader + Debug>(file: &[u8]) -> H {
    let header = H::read(file).expect("the bytes hold the header");
    assert_eq!(&file[header.range()], &header.to_bytes()[..], "the bytes read are the bytes given back");
    header
}

/// The round trip on `files` random files from `make`: wherever [`HeaderReader::read`] accepts
/// one, the bytes it gives back are the bytes it read. Fails if it accepts too few for that to
/// mean anything, so a maker that stops passing the reader's check is noticed.
#[track_caller]
pub(crate) fn round_trips<H: HeaderReader + Debug>(files: u32, mut make: impl FnMut(&mut Noise) -> Vec<u8>) {
    let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
    let mut accepted = 0;
    for _ in 0..files {
        let file = make(&mut noise);
        if let Some(header) = H::read(&file) {
            assert_eq!(&file[header.range()], &header.to_bytes()[..], "{header:?}");
            accepted += 1;
        }
    }
    assert!(accepted * 2 >= files, "only {accepted} of {files} random files were read");
}

/// Random bytes, the same on every run: xorshift64*, which needs no crate and is plenty for
/// filling headers.
pub(crate) struct Noise(pub(crate) u64);

impl Noise {
    /// The next 64 random bits.
    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A random byte.
    pub(crate) fn byte(&mut self) -> u8 {
        self.next().to_le_bytes()[0]
    }

    /// `len` random bytes.
    pub(crate) fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.byte()).collect()
    }
}

/// Checks a medium two ways: inside a bundle, against what the format says of every medium, and
/// against its kind's own schema, run through the RFC 8610 reference tool where it is installed.
///
/// The schemas are vendored from the specifications by `just vendor-media` into `rom-id`'s
/// `tests/media`, and read from there rather than kept twice. Without the tool, the second check is
/// skipped with a message: `gem install cddl` turns it on, and `CDDL_BIN` names it where it is not
/// found on its own.
#[cfg(feature = "medium")]
#[track_caller]
pub(crate) fn conforms(medium: &one_saves::Medium) {
    use one_saves::{Bundle, Game, Header, Part, Path, Slug};

    // A save whose game has a `wii` medium names the Wii, which makes its part one file of the
    // title's directory. No other kind here ties the save down.
    let wii = medium.kind.as_str() == "wii";
    let system = wii.then(|| Slug::parse("wii").expect("a slug"));
    let mut part = Part::new(0, [0]);
    if wii {
        part = part.path(Path::name("banner.bin").expect("a path"));
    }
    let header = Header::default().system(system).game(Game::default().medium(medium.clone()));
    let bundle = Bundle::new(header, vec![part]);
    if let Err(error) = bundle.validate() {
        panic!("{medium:?} is not a medium the format takes: {error}");
    }

    let Some(cddl) = cddl::tool() else { return };
    let schema = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../rom-id/tests/media")
        .join(format!("{}.cddl", medium.kind));
    assert!(schema.is_file(), "no schema at {}: run `just vendor-media`", schema.display());
    let instance = cddl::scratch(&medium.to_cbor().to_cbor_data());
    let output = std::process::Command::new(cddl)
        .arg(&schema)
        .arg("validate")
        .arg(&instance)
        .output()
        .expect("the cddl tool runs");
    let _ = std::fs::remove_file(&instance);
    assert!(
        output.status.success(),
        "{medium:?} fails {}:\n{}{}",
        schema.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Finding the reference tool, and a file to hand it.
#[cfg(feature = "medium")]
mod cddl {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The `cddl` tool, or `None` after saying once that the schema checks are skipped.
    pub(super) fn tool() -> Option<&'static Path> {
        static TOOL: OnceLock<Option<PathBuf>> = OnceLock::new();
        TOOL.get_or_init(|| {
            let found = find();
            if found.is_none() {
                eprintln!(
                    "cddl is not installed, so no medium is checked against its schema: `gem install cddl`"
                );
            }
            found
        })
        .as_deref()
    }

    /// Where the tool is: `CDDL_BIN`, then `PATH`, then the folder RubyGems puts its programs in,
    /// which Homebrew's Ruby leaves off `PATH`. The same search the specifications' tests make.
    fn find() -> Option<PathBuf> {
        if let Some(bin) = std::env::var_os("CDDL_BIN") {
            return Some(bin.into());
        }
        let on_path = std::env::var_os("PATH")
            .into_iter()
            .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
            .map(|dir| dir.join("cddl"))
            .find(|bin| bin.is_file());
        if on_path.is_some() {
            return on_path;
        }
        ["gem", "/opt/homebrew/opt/ruby/bin/gem", "/usr/local/opt/ruby/bin/gem"].into_iter().find_map(|gem| {
            let out = Command::new(gem).args(["environment", "gemdir"]).output().ok()?;
            let bin = Path::new(String::from_utf8(out.stdout).ok()?.trim()).join("bin/cddl");
            (out.status.success() && bin.is_file()).then_some(bin)
        })
    }

    /// A file of its own in the temporary folder holding `bytes`, for one run of the tool. Tests
    /// run on several threads at once, so each gets a name no other has.
    pub(super) fn scratch(bytes: &[u8]) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("disc-id-{}-{}.cbor", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, bytes).expect("the temporary folder takes a file");
        path
    }
}

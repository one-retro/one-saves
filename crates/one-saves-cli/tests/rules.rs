//! What the specification asks of a tool that acts on a bundle, end to end through the binary: what
//! it declines, what it says of a payload only one console takes, and the names it writes.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use one_saves::{BoundTo, Bundle, Header, Part, PartKind, Shape, Slug};

/// A directory of this test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("1saves-rules-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn run(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_1saves"))
        .current_dir(directory)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn ok(directory: &Path, arguments: &[&str]) -> String {
    let output = run(directory, arguments);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "1saves {arguments:?} failed: {error}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn refused(directory: &Path, arguments: &[&str]) -> String {
    let output = run(directory, arguments);
    assert!(!output.status.success(), "1saves {arguments:?} succeeded");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn slug(text: &str) -> Slug {
    Slug::parse(text).unwrap()
}

fn write(directory: &Path, name: &str, bundle: &Bundle) {
    std::fs::write(directory.join(name), bundle.to_vec().unwrap()).unwrap();
}

#[test]
fn a_shape_nobody_knows_is_kept_and_not_acted_on() {
    let root = scratch("shape");
    let shape = Shape::from_slug(slug("later-shape"));
    write(&root, "later.1saves", &Bundle::new(Header::new(shape), vec![Part::new(0, [1, 2, 3])]));

    for arguments in
        [&["extract", "later.1saves", "-o", "out"][..], &["extract", "later.1saves", "--to", "mgba"]]
    {
        let error = refused(&root, arguments);
        assert!(error.contains("later-shape"), "{error}");
    }
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1, "nothing was written");

    // It is still a bundle, and a part named by its id is still that part.
    ok(&root, &["verify", "later.1saves"]);
    ok(&root, &["extract", "later.1saves", "--part", "0", "-o", "part"]);
    assert_eq!(std::fs::read(root.join("part")).unwrap(), [1, 2, 3]);
}

/// Validation holds the shapes it knows to how deep they nest. A file can nest any other without end,
/// so nothing walks into one, not even to say what is bound to a console.
#[test]
fn what_a_shape_nobody_knows_holds_is_not_walked_into() {
    let root = scratch("deep");
    let later = |part| Bundle::new(Header::new(Shape::from_slug(slug("later-shape"))), vec![part]);
    let nest = |inner: &Bundle| later(Part::new(0, inner.to_vec().unwrap()).kind(PartKind::Bundle));
    let mut bundle = later(Part::new(0, [1, 2, 3]).binding(slug("device")));
    for _ in 0..64 {
        bundle = nest(&bundle);
    }
    write(&root, "deep.1saves", &bundle);
    let said = ok(&root, &["extract", "deep.1saves", "--part", "0", "-o", "part"]);
    assert!(!said.contains("bound to"), "{said}");
    ok(&root, &["inspect", "deep.1saves"]);
}

#[test]
fn a_payload_bound_to_one_console_is_said_to_be() {
    let root = scratch("bound");
    let save = |parts| Bundle::new(Header::new(Shape::Save).system(slug("ps3")), parts);
    let bound = |binding: &str| Part::new(0, [1, 2, 3]).binding(slug(binding));
    let extract = |bundle: &Bundle, more: &[&str]| {
        write(&root, "save.1saves", bundle);
        ok(&root, &[&["extract", "save.1saves", "-o", "out", "--force"], more].concat())
    };

    let console = bound("device").bound_to(BoundTo::default().device([0xab; 16]));
    let said = extract(&save(vec![console.clone()]), &[]);
    assert!(said.contains("1 part is bound to the console that wrote it, console h'abab"), "{said}");
    assert!(extract(&save(vec![bound("account")]), &[]).contains("the account that wrote it"));
    assert!(extract(&save(vec![bound("medium")]), &[]).contains("the thing it was read off"));
    // A later version's binding still says that much.
    assert!(extract(&save(vec![bound("region")]), &[]).contains("`region`"));

    // Only the part that was asked for has anything to say, and a portable save has nothing.
    let free = Part::new(1, [4, 5, 6]).role(slug("cartridge"));
    let both = save(vec![console, free.clone()]);
    assert!(extract(&both, &["--part", "0"]).contains("bound to"));
    assert!(!extract(&both, &["--part", "1"]).contains("bound to"));
    assert!(!extract(&save(vec![free]), &[]).contains("bound to"));
}

#[test]
fn a_name_the_registry_lists_is_written_as_its_slug() {
    let root = scratch("names");
    std::fs::write(root.join("a.sav"), [7u8; 8192]).unwrap();
    for (typed, slug) in [("famicom", "nes"), ("megadrive", "genesis"), ("SNES", "snes"), ("nes", "nes")] {
        ok(&root, &["convert", "a.sav", "--system", typed, "-o", "a.1saves", "--force"]);
        let bundle = Bundle::from_slice(&std::fs::read(root.join("a.1saves")).unwrap()).unwrap();
        assert_eq!(bundle.header.system.as_ref().map(Slug::as_str), Some(slug), "{typed}");
    }
    for (flag, typed) in [("--system", "my-console"), ("--role", "my-socket"), ("--role", "disk-0")] {
        let error = refused(&root, &["convert", "a.sav", flag, typed, "-o", "b.1saves"]);
        assert!(error.contains(typed), "{error}");
        assert!(!root.join("b.1saves").exists());
    }
    ok(&root, &["convert", "a.sav", "--system", "gb", "--role", "cartridge", "-o", "b.1saves"]);
}

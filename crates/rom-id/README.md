# rom-id

Identify a cartridge ROM dump: which system it is for, what its header says, and the hardware on
its cartridge.

```rust,no_run
let mut file = std::fs::File::open("Pokemon - Crystal Version (USA, Europe) (Rev 1).gbc")?;
let name = "Pokemon - Crystal Version (USA, Europe) (Rev 1).gbc";
if let Some(id) = rom_id::identify_file(Some(name), &mut file)? {
    println!("{} {:?}", id.system.slug, id.title);
    if let Some(clock) = id.cartridge.clock {
        println!("its saves carry {}", clock.key());
    }
}
# Ok::<(), std::io::Error>(())
```

## What it reads

A header the console checks settles the system, whatever the file is called: the Nintendo logo on
a Game Boy or GBA, `SEGA` on a Mega Drive, `TMR SEGA` on a Master System or Game Gear, the CRCs a
DS checks, the N64 magic in whichever byte order the dump is in, the containers dumpers wrap NES
(iNES, NES 2.0 and UNIF), Lynx and Atari 7800 ROMs in. A console that checks nothing, such as an Atari 2600 or a PC Engine,
leaves only the file's name, and the answer says so: `Evidence::Name` rather than
`Evidence::Header`. A name whose extension is shared, such as `.bin`, is narrowed by the folder the
file sits in, read through the registry's names for each system. When nothing settles it the
answer is `None`, never a guess.

Beside the system, an answer carries what a save manager needs. Each comes from the header's
reader in the `headers` module, by the rules the kind's page gives, so the answer and the
`medium` a header gives never disagree:

- **The save memory**, one entry for each chip, with its kind and size, and its part and cell
  width where the board settles them. It comes from the header where it says: a Game Boy's
  cartridge type and RAM size, a SNES board's SRAM, NES 2.0's PRG NVRAM, a WonderSwan's footer, an
  N64 homebrew header, a Lynx header's EEPROM. A retail N64 header says nothing about its chip, so
  that comes from the game ID: `n64::cartridge("NSME", None)` answers for every retail game, with
  or without the ROM, and says whether the game also keeps saves in a Controller Pak. A DS header
  says nothing either, so `nds::cartridge("AMCE")` answers from the game code, out of the table
  melonDS keeps and SkyEmu carries under the MIT licence, about 6,800 games. `None` means the
  header does not say, and an empty list means the cartridge keeps no save.
- **The clock chip**, one for each chip key of the Universal Saves Format. On the Game Boy those
  are the MBC3, HuC-3, TAMA5 and TPP1, on the SNES the S-RTC and RTC-4513, and on the N64 the
  Joybus clock.
- **The bytes a catalog hashes**: everything after a dumper's or copier's header, and the byte
  order an N64 dump is in, so a No-Intro digest can be computed without guessing.

Some of what a page allows takes more of the ROM than identification reads. A GBA's save chip and
its Seiko S-3511A come from library strings anywhere in the ROM, so `gba_save` and
`GbaHeader::read` give them to a caller holding the ROM. A Mega Drive's `RA` block declares a save,
which the genesis page leaves to the board, so `BackupRam::save` gives it to a caller that lays a
save out as the developer meant it.

## I/O is the caller's

Nearly every header sits at one of a few fixed places near the start of a file or at its end, and
which ones depends only on its length. `Probe::windows` lists them, a few kilobytes in all, so a
caller reading asynchronously, out of an archive or over a network reads them its own way and
`Probe::identify` decides. A few headers send their reader further, to a place the first bytes
name: the instruction a SNES ROM's reset vector points at, an SDSC header's strings, a 64DD
development disk's system block. So after the caller supplies the windows, `windows` lists the
bytes the readers looked for and did not find. The caller reads those too, until it lists none:

```rust
let rom = vec![0u8; 0x8000];
let mut probe = rom_id::Probe::new(rom.len() as u64);
loop {
    let windows = probe.windows();
    if windows.is_empty() {
        break;
    }
    for window in windows {
        let bytes = rom[window.start as usize..window.end as usize].to_vec();
        probe.supply(window.start, bytes);
    }
}
assert_eq!(probe.identify(None), rom_id::identify_bytes(None, &rom));
```

A later round asks only for what a reader looked at, one byte for a SNES ROM, so the reads stay a
few kilobytes whatever the ROM's size. A caller that reads one round and stops gets the answer the
fixed places give, which differs only where a header's details lie past them. `identify_file`
reads every round through the `RomFile` trait, implemented for a byte slice, a `File` and anything
`Read + Seek`; `identify_bytes` takes the whole ROM.

## Every field of a header

Identifying a ROM takes a few of its header's fields. The `headers` module reads all of them,
padding, reserved bytes and checksums included, into one type for each header format. There is
one for every kind of medium with a header to read. `nes::Ines` reads iNES 1.0 and NES 2.0,
`gb::GbHeader` a Game Boy's $0100 to $014F, and `snes::SnesHeader` a SNES header and its
extension. A module is named for its kind (`headers::genesis`), or for its format where
one format serves several kinds (`headers::crt` for the C64, C128, Plus/4 and VIC-20,
`headers::sfo` for the PSP, PS3, Vita and PS4). Each type implements `HeaderReader`:

```rust
use rom_id::headers::{HeaderReader, nes::Ines};

let mut file = vec![0u8; 16 + 0x8000 + 0x2000];
file[..8].copy_from_slice(b"NES\x1A\x02\x01\x01\x00");
let ines = Ines::read(&file).expect("an iNES header");
assert_eq!(ines.mapper(), 0);
// What it gives back is what it read, from where it read it.
assert_eq!(&file[ines.range()], &ines.to_bytes()[..]);
```

`read` answers `None` for bytes that are not its header. `to_bytes` gives back exactly the bytes
`read` took, and `offset` says where they sat. A fact the file shows beside the header, such as
where a SNES header sat, is a field of the type too.

The bytes `read` takes are the ones the header sits in: a ROM as dumped, or a file a caller took
out of a package, such as a `PARAM.SFO` or a JAR's manifest. Taking a file out of a container,
decompressing it or decrypting it is the caller's job, so the crate needs no decoder for any of
them. Disc headers are read by the same trait in `disc-id`, which takes a disc's user data.

With the `medium` feature, `one_saves::Medium::from(&header)` gives the `medium` a Universal Saves
bundle's `game` map carries. It has the keys the kind's page defines, and follows the page's
rules on what a header can vouch for. A key whose source is a database, such as a board's name,
is left out. Where a kind reads several headers from separate files, its module has a `Sources`
struct of references to convert from, such as `n3ds::Sources` for a 3DS title's NCCH, NCSD,
ExHeader and SMDH. Where the header alone cannot say which kind it is, the conversion is
`TryFrom`, failing with `NoMedium`.

Text a page says is Shift JIS or GB2312 is decoded whole in the medium, through `encoding_rs`.
A Mega Drive's title for Japan is one, and an iQue game's title another. Text whose bytes are not
well-formed is left out. A header type's own text accessors read only the characters that take one byte,
and answer the same with the feature or without it.

The Atari 2600 has no header, and four kinds take their facts from a database alone: the
Jaguar, the Super A'Can, the V.Smile and MAME. None of them has a reader.

## Excerpts

A save state can point at bytes of the ROM it does not hold. A SNES's HDMA tables are the case:
the state keeps each channel's registers, and the table they point at is often in the ROM.
`excerpt::snes::hdma` walks one frame of HDMA from the registers and returns the bytes it read
from the ROM. The result is in the runs an `excerpt` part carries: joined, split where the bus
stops being consecutive, ordered, and no more than 16 KiB. With the `medium` feature,
`excerpt::parts` turns them into `one_saves::Part`s.

## Saves named by the game

Some systems keep a save under a name the ROM's contents give rather than under the ROM's own
name. A PICO-8 cart saves under the id it passes to `cartdata()`, in a folder every cart shares,
so until it has saved nothing beside it says which save is its. `save_names` reads those names out
of the ROM: the ids a `.p8` or `.p8.png` cart's code passes, a string as it is or a variable
followed to what it is given, and the ids a P8 core's compiled `.p8c` recorded for itself and the
carts it bundles. `names_its_saves` answers from the name alone, so a caller knows which ROMs to
read.

| Feature | What it adds | What it costs |
| ------- | ------------ | ------------- |
| `pico8` (default) | `save_names` for a `.p8` and a `.p8c`, and the `pico8` module | nothing |
| `pico8-png` | a cart in a picture, `.p8.png`, as well; without it one is named and refused | `png`, to read the cart out of the pixels |
| `medium` | `Medium::from` each header type, and `Excerpt::to_part` | `one-saves`, and with it `dcbor` and `sha2`; `encoding_rs`, to decode Shift JIS and GBK titles |

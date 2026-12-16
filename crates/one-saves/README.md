# one-saves

The [Universal Saves Format][spec] (`.1saves`, `1SAV`): a portable, self-describing CBOR container
for retro console save files and everything attached to them, an emulator's save states and
screenshots among it.

```rust,no_run
use one_saves::Bundle;

let bundle = Bundle::from_slice(&std::fs::read("card.1saves")?)?;
for part in &bundle.parts {
    println!("part {} is {} bytes", part.id, part.payload.len());
}
println!("content hash: {}", bundle.content_hash()?);
```

## What it does

- **Decodes and encodes** bundles, enforcing the deterministic encoding the format rests on.
- **Validates** every structural rule, at every depth: what each shape may hold, normalized nested
  bundles, part addressing, hash-value ordering, and the rules that make `size` present exactly
  where it is needed. One malformed save fails the card it sits on, since what a decoder salvaged
  would be a bundle nobody wrote.
- **Reads a bundle's shape** — a save, a save state, a screenshot, a card, a device or a
  collection — and holds its header and its parts to that shape's rules, so every consumer reads
  the same file the same way. A state names the core it loads into, holds exactly one `state` part
  and at most one screenshot, and says when and with what it was taken. It can also hold the runs
  of the ROM its data points at, as `excerpt` parts. Each gives its offset in the ROM, and the
  address the core read it at where the producer knows it. `Bundle::rom_byte_at_offset` looks a
  byte up through them.
- **Reads what a game ships on**, its `medium`: the kind of cartridge or card, the memory it saves
  to and its clock. The keys a kind defines for itself, from 8 up, are kept as CBOR for that kind's
  page to read.
- **Reads the archive map** after the parts, where a bundle has one. It says when the save was
  played and captured, the files it came in and where their bytes went, and the object it was read
  from. It also holds credits, rights, and the files kept with it as attachments. Every rule on it is checked, its EDTF dates
  among them, and so is the restriction every bundle inside has to repeat.
- **Reads a bundle as it arrives**, with `stream::Reader`: a push parser that judges the header
  before any part has arrived and each part before its payload, hands each payload on as it goes
  by, and holds no more than the limits it is given, whatever the input. It accepts exactly what
  `Bundle::from_slice` accepts, refuses the rest with the same errors, and does no I/O of its own,
  so it runs under an async runtime without depending on one.
- **Checks every part's digest** against its payload, at every depth, on the way in and on the
  way out. A part's bytes are inline and never compressed, so a bundle's *content hash* is the
  hash of its file: a pure function of what it says, and what a content-addressable store keys on.
- **Types the extension keys the specification defines** — a clock reading and every clock chip
  under it, a label, an icon, a directory's dates and entries, an N64 cartridge's chip — so a
  caller asks `extensions.get::<Label>()` rather than walking CBOR. A producer's own key is a type
  implementing the same `Extension` trait.
- **Round-trips what it does not understand.** An extension key from a producer you have never
  heard of survives unchanged, wherever it sits and whatever it holds. So do an integer key from a
  later version, an element a later version puts after the archive map, and a name a later version
  adds to a list the specification owns. Decoding and re-encoding gives back the bytes it was
  handed, for every file it accepts. The one extension
  value it checks is `x.1sav.n64`, since an N64 cartridge's chip fixes how long its payload is.

## Two strictness modes

`Strictness::Decoder` is what to ship. It keeps and round-trips an unrecognised integer key, and a
value missing from a list the specification owns, because either can only be a later version's.
Those lists are the shapes, card formats, bindings, device kinds, origins, part kinds, memory types
and an archive's credit roles.

`Strictness::Schema` is the schema of the version this crate implements, exactly, which rejects
both. It is what the conformance corpus tests, and it is not what a shipped decoder should do.

## Conformance

Passes all 342 cases of the corpus published with the specification, plus direct tests for the four
properties the corpus README says a green run cannot prove. See the [workspace README][root].

## Features

- `multithread` (off) — `Arc` rather than `Rc` under `dcbor`, which is what makes `Bundle` and
  everything reachable from it `Send` and `Sync`. Turn it on to hold a bundle across an `.await`
  in a future that has to be `Send`. It changes no behaviour and no encoding; the cost is atomic
  reference counting, which a caller that stays on one thread has no use for.

[spec]: https://docs.1retro.com/specifications/universal-saves-format/
[root]: https://github.com/one-retro/one-saves

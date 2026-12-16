//! The `.cfg` file beside a `.bin` file, and the variables of its `[vars]` section.

use crate::headers::HeaderReader;

/// A `.cfg` file: its bytes as they are, and the variables its `[vars]` sections set.
///
/// The file is text in sections, each opened by a name in brackets. `;` starts a comment.
/// `[mapping]` and the others say where the `.bin` file's words go; this type keeps them in
/// [`text`](IntvCfg::text) but reads only `[vars]`, whose lines set a variable each, as `name =
/// value`. jzIntv reads section names in any case, and variable names as written.
///
/// ```
/// use rom_id::headers::{HeaderReader, intellivision::{CfgValue, IntvCfg}};
///
/// let cfg = IntvCfg::read(b"[mapping]\n$0000 - $1FFF = $5000\n[vars]\njlp = 3 ; on\nname = \"Quest\"\n").unwrap();
/// assert_eq!(cfg.int("jlp"), Some(3));
/// assert_eq!(cfg.vars[1].value, CfgValue::Text("Quest".to_owned()));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntvCfg {
    /// The file, byte for byte.
    pub text: Vec<u8>,
    /// The variables its `[vars]` sections set, in the file's order.
    pub vars: Vec<CfgVar>,
}

/// One line of a `[vars]` section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfgVar {
    /// The variable's name, as written.
    pub name: String,
    /// Its value.
    pub value: CfgValue,
}

/// A variable's value, read as jzIntv's lexer reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CfgValue {
    /// Decimal digits, which a minus sign may lead.
    Decimal(i64),
    /// Hexadecimal digits after a `$`, or with a letter from A to F among them.
    Hex(u32),
    /// Text between double quotes, without them.
    Text(String),
    /// Anything else, a date among them, as written.
    Other(String),
}

impl HeaderReader for IntvCfg {
    /// Reads a `.cfg` file, given whole. It has to be text, with no NUL, and open at least one
    /// section.
    fn read(file: &[u8]) -> Option<Self> {
        if file.contains(&0) {
            return None;
        }
        let text = String::from_utf8_lossy(file);
        let mut section = None;
        let mut vars = Vec::new();
        for line in text.split(['\n', '\r']) {
            let line = uncommented(line).trim();
            if let Some(name) = line.strip_prefix('[') {
                section = Some(name.split(']').next().unwrap_or_default().to_ascii_lowercase());
            } else if section.as_deref() == Some("vars") {
                let Some((name, value)) = line.split_once('=') else { continue };
                let name = name.trim();
                if !name.is_empty() {
                    vars.push(CfgVar { name: name.to_owned(), value: CfgValue::parse(value.trim()) });
                }
            }
        }
        section.map(|_| IntvCfg { text: file.to_vec(), vars })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.text.clone()
    }
}

/// A line up to its comment: the first `;` outside double quotes.
fn uncommented(line: &str) -> &str {
    let mut quoted = false;
    for (at, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => return &line[..at],
            _ => {}
        }
    }
    line
}

impl CfgValue {
    /// A value as written after the `=`.
    fn parse(value: &str) -> CfgValue {
        let hex = |digits: &str| {
            (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| u32::from_str_radix(digits, 16).ok())
                .flatten()
        };
        let decimal = value.strip_prefix('-').unwrap_or(value);
        if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
            CfgValue::Text(value[1..value.len() - 1].to_owned())
        } else if !decimal.is_empty() && decimal.bytes().all(|b| b.is_ascii_digit()) {
            value.parse().map_or_else(|_| CfgValue::Other(value.to_owned()), CfgValue::Decimal)
        } else if let Some(n) = value.strip_prefix('$').map_or_else(|| hex(value), hex) {
            CfgValue::Hex(n)
        } else {
            CfgValue::Other(value.to_owned())
        }
    }
}

impl IntvCfg {
    /// The first number a variable of this name is set to, as jzIntv takes it.
    #[must_use]
    pub fn int(&self, name: &str) -> Option<i64> {
        self.vars.iter().filter(|var| var.name == name).find_map(|var| match var.value {
            CfgValue::Decimal(n) => Some(n),
            CfgValue::Hex(n) => Some(i64::from(n)),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    #[test]
    fn a_cfg_files_vars_read() {
        let text = b"; made by as1600\r\n[mapping]\r\n$0000 - $1FFF = $5000\r\n[VARS]\r\nname = \"A; B\"\r\n\
                     ecs = 1\r\nvoice=$1A\r\njlp_flash = 1F ; sectors\r\nyear = 2019-05-01\r\nkc_compat = -3\r\n\
                     ecs = 0\r\n[macro]\r\nR\r\n";
        let cfg: IntvCfg = read_back(text);
        let values: Vec<_> = cfg.vars.iter().map(|var| (var.name.as_str(), var.value.clone())).collect();
        assert_eq!(
            values,
            [
                ("name", CfgValue::Text("A; B".to_owned())),
                ("ecs", CfgValue::Decimal(1)),
                ("voice", CfgValue::Hex(0x1A)),
                ("jlp_flash", CfgValue::Hex(0x1F)),
                ("year", CfgValue::Other("2019-05-01".to_owned())),
                ("kc_compat", CfgValue::Decimal(-3)),
                ("ecs", CfgValue::Decimal(0)),
            ]
        );
        assert_eq!(cfg.int("ecs"), Some(1), "the first wins");
        assert_eq!(cfg.int("name"), None);
    }

    #[test]
    fn a_file_with_no_vars_is_a_cfg_still() {
        let cfg: IntvCfg = read_back(b"[mapping]\n$0000 - $1FFF = $5000\n");
        assert_eq!(cfg.vars, vec![]);
    }

    #[test]
    fn what_is_not_a_cfg_file_is_not_read() {
        assert_eq!(IntvCfg::read(b""), None);
        assert_eq!(IntvCfg::read(b"jlp = 3\n"), None, "no section");
        assert_eq!(IntvCfg::read(b"[vars]\njlp = 3\0\n"), None, "a NUL, which text has none of");
    }

    #[test]
    fn any_cfg_read_gives_its_bytes_back() {
        round_trips::<IntvCfg>(300, |noise: &mut Noise| {
            let mut text = b"[vars]\n".to_vec();
            let len = usize::from(noise.byte());
            text.extend(noise.bytes(len).into_iter().map(|b| b.max(1)));
            text
        });
    }
}

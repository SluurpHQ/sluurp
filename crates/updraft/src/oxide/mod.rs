//! Tailwind's scanner, Oxide (`crates/oxide` of Tailwind CSS v4.3.3, MIT): finds the class names in a project's
//! files as Tailwind's CLI does. Updraft's changes to it are listed in `CHANGES.md` beside this file.

/// Builds a byte classifier for an enum, as Oxide's `ClassifyBytes` derive did: `#[bytes(b'a', …)]` and
/// `#[bytes_range(b'a'..=b'z', …)]` name the bytes of a variant, `#[fallback]` the variant for every other byte. It
/// adds a 256-entry `TABLE` made at compile time, and `From<u8>` and `From<&u8>` reading it.
macro_rules! classify_bytes {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$kind:ident $(($($arg:tt)*))?])* $variant:ident ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis enum $name { $($variant),* }

        impl $name {
            pub const TABLE: [$name; 256] = {
                let mut fallback: Option<$name> = None;
                let mut set: [Option<$name>; 256] = [None; 256];
                $( $( crate::oxide::classify_bytes!(@attr set, fallback, $name::$variant, $kind $(($($arg)*))?); )* )*
                let Some(fallback) = fallback else { panic!("a variant marked #[fallback] is missing") };
                let mut table = [fallback; 256];
                let mut i = 0;
                while i < 256 {
                    if let Some(v) = set[i] {
                        table[i] = v;
                    }
                    i += 1;
                }
                table
            };
        }

        impl From<u8> for $name {
            fn from(byte: u8) -> Self {
                $name::TABLE[byte as usize]
            }
        }

        impl From<&u8> for $name {
            fn from(byte: &u8) -> Self {
                $name::TABLE[*byte as usize]
            }
        }
    };
    (@attr $set:ident, $fallback:ident, $v:expr, fallback) => {
        $fallback = Some($v);
    };
    (@attr $set:ident, $fallback:ident, $v:expr, bytes($($b:literal),* $(,)?)) => {
        $( $set[$b as usize] = Some($v); )*
    };
    (@attr $set:ident, $fallback:ident, $v:expr, bytes_range($($lo:literal ..= $hi:literal),* $(,)?)) => {
        $(
            let mut b: u8 = $lo;
            loop {
                $set[b as usize] = Some($v);
                if b == $hi {
                    break;
                }
                b += 1;
            }
        )*
    };
}
pub(crate) use classify_bytes;

pub mod cursor;
pub mod extractor;
pub mod fast_skip;
pub mod glob;
pub mod paths;
pub mod scanner;
pub mod throughput;

pub use glob::GlobEntry;
pub use scanner::sources::PublicSourceEntry;
pub use scanner::ChangedContent;
pub use scanner::Scanner;

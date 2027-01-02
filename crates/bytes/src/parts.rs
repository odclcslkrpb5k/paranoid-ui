//! Numbers, texts and lists with their limits, and the macros that write messages. Numbers are little-endian.

use std::fmt;

use crate::Nonsense;

/// The bytes of a message that are still to be read.
#[derive(Debug)]
pub struct Rest<'a>(&'a [u8]);

impl<'a> Rest<'a> {
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    /// # Errors
    /// When there are fewer.
    pub fn some(&mut self, count: usize) -> Result<&'a [u8], Nonsense> {
        let (some, rest) = self.0.split_at_checked(count).ok_or(Nonsense)?;
        self.0 = rest;
        Ok(some)
    }

    fn array<const COUNT: usize>(&mut self) -> Result<[u8; COUNT], Nonsense> {
        let (some, rest) = self.0.split_first_chunk().ok_or(Nonsense)?;
        self.0 = rest;
        Ok(*some)
    }

    /// Bytes that are kept free. Whoever puts something there means something else than this version.
    ///
    /// # Errors
    /// When something is there.
    pub fn zeros<const COUNT: usize>(&mut self) -> Result<(), Nonsense> {
        if self.array::<COUNT>()? == [0; COUNT] { Ok(()) } else { Err(Nonsense) }
    }

    /// Nothing may be left.
    ///
    /// # Errors
    /// When something is.
    pub const fn end(self) -> Result<(), Nonsense> {
        if self.0.is_empty() { Ok(()) } else { Err(Nonsense) }
    }
}

/// Something that can be in a message.
pub trait Part: Sized {
    fn put(&self, out: &mut Vec<u8>);

    /// # Errors
    /// When what comes next is no such thing.
    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense>;
}

macro_rules! numbers {
    ($($type:ty)*) => {$(
        impl Part for $type {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }

            fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
                rest.array().map(Self::from_le_bytes)
            }
        }
    )*};
}

numbers!(u8 u32 u64 i32);

impl Part for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        match u8::take(rest)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Nonsense),
        }
    }
}

/// A length. All that has one has a limit far below what would not fit.
fn put_length(length: usize, out: &mut Vec<u8>) {
    u32::try_from(length).unwrap_or(u32::MAX).put(out);
}

/// Reads as many bytes as they say they are, but never more than `most`.
fn take_bytes<'a>(rest: &mut Rest<'a>, most: usize) -> Result<&'a [u8], Nonsense> {
    let length = usize::try_from(u32::take(rest)?).map_err(|_huge| Nonsense)?;
    if length > most { Err(Nonsense) } else { rest.some(length) }
}

/// A text of at most so many characters, which are Unicode scalar values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Text<const MOST: usize>(String);

impl<const MOST: usize> Text<MOST> {
    /// `None` when it is too long.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        text.chars().nth(MOST).is_none().then_some(Self(text))
    }

    /// As much as there is room for, with a sign for what was left out. For what comes from a document, which may be as long
    /// as it likes.
    #[must_use]
    pub fn cut(text: &str) -> Self {
        if text.chars().nth(MOST).is_none() {
            return Self(text.to_owned());
        }
        let shown = text.chars().take(MOST.saturating_sub(1));
        Self(shown.chain(std::iter::once('…')).take(MOST).collect())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<const MOST: usize> Part for Text<MOST> {
    fn put(&self, out: &mut Vec<u8>) {
        put_length(self.0.len(), out);
        out.extend_from_slice(self.0.as_bytes());
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        let bytes = take_bytes(rest, MOST.saturating_mul(4))?;
        Self::new(str::from_utf8(bytes).map_err(|_no_text| Nonsense)?).ok_or(Nonsense)
    }
}

/// A text of at most so many bytes, of which a part would mean something else: an address, the name of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Address<const MOST: usize>(String);

impl<const MOST: usize> Address<MOST> {
    /// `None` when it is too long. One in a document may be: leave it out then.
    #[must_use]
    pub fn new(address: impl Into<String>) -> Option<Self> {
        let address = address.into();
        (address.len() <= MOST).then_some(Self(address))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<const MOST: usize> Part for Address<MOST> {
    fn put(&self, out: &mut Vec<u8>) {
        put_length(self.0.len(), out);
        out.extend_from_slice(self.0.as_bytes());
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        let bytes = take_bytes(rest, MOST)?;
        Ok(Self(str::from_utf8(bytes).map_err(|_no_text| Nonsense)?.to_owned()))
    }
}

/// At most so many bytes, whatever they are.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Bytes<const MOST: usize>(Vec<u8>);

impl<const MOST: usize> Bytes<MOST> {
    /// `None` when there are too many.
    #[must_use]
    pub fn new(bytes: impl Into<Vec<u8>>) -> Option<Self> {
        let bytes = bytes.into();
        (bytes.len() <= MOST).then_some(Self(bytes))
    }

    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    #[must_use]
    pub fn into_vec(self) -> Vec<u8> {
        self.0
    }
}

/// How many, and not which: they are what somebody reads.
impl<const MOST: usize> fmt::Debug for Bytes<MOST> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bytes({})", self.0.len())
    }
}

impl<const MOST: usize> Part for Bytes<MOST> {
    fn put(&self, out: &mut Vec<u8>) {
        put_length(self.0.len(), out);
        out.extend_from_slice(&self.0);
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        take_bytes(rest, MOST).map(|bytes| Self(bytes.to_vec()))
    }
}

/// At most so many of something.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct List<T, const MOST: usize>(Vec<T>);

impl<T, const MOST: usize> Default for List<T, MOST> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T, const MOST: usize> List<T, MOST> {
    /// `None` when there are too many.
    #[must_use]
    pub fn new(all: impl Into<Vec<T>>) -> Option<Self> {
        let all = all.into();
        (all.len() <= MOST).then_some(Self(all))
    }

    #[must_use]
    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
}

impl<T: Part, const MOST: usize> Part for List<T, MOST> {
    fn put(&self, out: &mut Vec<u8>) {
        put_length(self.0.len(), out);
        for one in &self.0 {
            one.put(out);
        }
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        let count = usize::try_from(u32::take(rest)?).map_err(|_huge| Nonsense)?;
        if count > MOST {
            return Err(Nonsense);
        }
        // Not asked for in advance: that there are so many is only a claim yet.
        (0..count).map(|_| T::take(rest)).collect::<Result<_, _>>().map(Self)
    }
}

impl<A: Part, B: Part> Part for (A, B) {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
        self.1.put(out);
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        Ok((A::take(rest)?, B::take(rest)?))
    }
}

/// Structures whose fields are written one after the other.
#[macro_export]
macro_rules! parts {
    ($($(#[$about:meta])* $name:ident { $($(#[$note:meta])* $field:ident: $type:ty,)* })*) => {$(
        $(#[$about])*
        pub struct $name { $($(#[$note])* pub $field: $type,)* }

        impl $crate::Part for $name {
            fn put(&self, out: &mut Vec<u8>) {
                $($crate::Part::put(&self.$field, out);)*
            }

            fn take(rest: &mut $crate::Rest<'_>) -> Result<Self, $crate::Nonsense> {
                Ok(Self { $($field: $crate::Part::take(rest)?,)* })
            }
        }
    )*};
}

/// Choices that are one byte, and nothing but the numbers named here.
#[macro_export]
macro_rules! numbered {
    ($($(#[$about:meta])* $name:ident { $($(#[$note:meta])* $number:literal $choice:ident,)* })*) => {$(
        $(#[$about])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($(#[$note])* $choice,)* }

        impl $name {
            /// Each number, and what it stands for: for a test that none is changed.
            #[must_use]
            pub const fn all() -> &'static [(u8, &'static str)] {
                &[$(($number, stringify!($choice)),)*]
            }
        }

        impl $crate::Part for $name {
            fn put(&self, out: &mut Vec<u8>) {
                out.push(match self { $(Self::$choice => $number,)* });
            }

            fn take(rest: &mut $crate::Rest<'_>) -> Result<Self, $crate::Nonsense> {
                match <u8 as $crate::Part>::take(rest)? {
                    $($number => Ok(Self::$choice),)*
                    _ => Err($crate::Nonsense),
                }
            }
        }
    )*};
}

/// Messages of one side: each has a number, and its fields one after the other.
#[macro_export]
macro_rules! messages {
    ($(#[$about:meta])* $name:ident {
        $($(#[$note:meta])* $number:literal $kind:ident { $($(#[$hint:meta])* $field:ident: $type:ty,)* })*
    }) => {
        $(#[$about])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum $name { $($(#[$note])* $kind { $($(#[$hint])* $field: $type,)* },)* }

        impl $name {
            /// The number of each message, with its name and its fields: for a test that none is changed.
            #[must_use]
            pub const fn all() -> &'static [(u8, &'static str)] {
                &[$(($number, stringify!($kind { $($field: $type,)* })),)*]
            }

            const fn kind(&self) -> u8 {
                match self { $(Self::$kind { .. } => $number,)* }
            }

            #[expect(clippy::allow_attributes, reason = "a message without fields uses none of these")]
            #[allow(unused_variables, clippy::ptr_arg, reason = "a message may have no fields")]
            fn put(&self, out: &mut Vec<u8>) {
                match self { $(Self::$kind { $($field,)* } => { $($crate::Part::put($field, out);)* })* }
            }

            fn take(kind: u8, rest: &mut $crate::Rest<'_>) -> Result<Self, $crate::Nonsense> {
                match kind {
                    $($number => Ok(Self::$kind { $($field: $crate::Part::take(rest)?,)* }),)*
                    _ => Err($crate::Nonsense),
                }
            }
        }
    };
}

parts! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    Color { red: u8, green: u8, blue: u8, opacity: u8, }

    /// Pixels from the top left corner of the room. May lie outside it while a button is held.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    Place { x: i32, y: i32, }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    Rectangle { x: i32, y: i32, width: i32, height: i32, }
}

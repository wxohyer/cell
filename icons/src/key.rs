use std::borrow::Cow;

/// Stable, namespaced icon identity. Categories and source paths are metadata.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IconRef(Cow<'static, str>);

const fn valid_key(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > 160 {
        return false;
    }
    let mut component = false;
    let mut slash = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'/' {
            if !component {
                return false;
            }
            slash = true;
            component = false;
        } else if c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' {
            component = true;
        } else {
            return false;
        }
        i += 1;
    }
    slash && component
}

impl IconRef {
    pub const fn from_static(key: &'static str) -> Self {
        assert!(valid_key(key), "invalid icon key");
        Self(Cow::Borrowed(key))
    }

    pub fn parse(key: impl Into<String>) -> Result<Self, crate::IconError> {
        let key = key.into();
        if !valid_key(&key) {
            return Err(crate::IconError::InvalidKey(key));
        }
        Ok(Self(Cow::Owned(key)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for IconRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

pub type IconKey = IconRef;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IconSize {
    #[default]
    Sm,
    Md,
    Lg,
    Xl,
}

impl IconSize {
    pub const fn pixels(self) -> u16 {
        match self {
            Self::Sm => 16,
            Self::Md => 20,
            Self::Lg => 24,
            Self::Xl => 32,
        }
    }
}

//! Exact borrowed source proof for a publication epoch replacement. Failure to
//! match a canonical spelling leaves the ordinary additive quote in place.
use super::*;
use serde_json::ser::{CharEscape, Formatter};
use std::{cell::Cell, io};

fn compact_matches<T: Serialize>(value: &T, expected: &[u8]) -> bool {
    struct Compare<'a>(Option<&'a [u8]>);
    impl io::Write for Compare<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self.0.and_then(|rest| rest.strip_prefix(bytes));
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut output = Compare(Some(expected));
    serde_json::to_writer(&mut output, value).is_ok() && output.0 == Some(&[])
}

// Value orders its maps independently of the typed serializer. Match named
// fields against the borrowed map and compare each leaf without building
// another SDK or author row. A mismatch latches false, so the serializer can
// finish without boxing an I/O error. Unrecognized codec representations
// (including deeper nesting or longer map keys) are misses.
fn value_matches<T: Serialize>(typed: &T, expected: &Value) -> bool {
    struct Scalar<'a, 'b> {
        current: &'a Cell<&'b Value>,
        matched: &'a Cell<bool>,
    }
    impl io::Write for Scalar<'_, '_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.matched.get() {
                self.matched.set(match (bytes, self.current.get()) {
                    (b"null", Value::Null)
                    | (b"true", Value::Bool(true))
                    | (b"false", Value::Bool(false)) => true,
                    (_, Value::Number(expected)) => std::str::from_utf8(bytes).is_ok_and(|text| {
                        if let Some(value) = expected.as_i64() {
                            text.parse::<i64>() == Ok(value)
                        } else if let Some(value) = expected.as_u64() {
                            text.parse::<u64>() == Ok(value)
                        } else {
                            text.bytes().any(|b| matches!(b, b'.' | b'e' | b'E'))
                                && text.parse::<f64>().ok().map(f64::to_bits)
                                    == expected.as_f64().map(f64::to_bits)
                        }
                    }),
                    _ => false,
                });
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    struct Match<'a, 'b> {
        current: &'a Cell<&'b Value>,
        matched: &'a Cell<bool>,
        stack: [Option<(&'b Value, usize)>; 128],
        depth: usize,
        key: [u8; 256],
        in_key: bool,
        text: usize,
    }
    impl<'b> Match<'_, 'b> {
        fn visit(&mut self, step: impl FnOnce(&mut Self) -> Option<()>) -> io::Result<()> {
            if self.matched.get() && step(self).is_none() {
                self.matched.set(false);
            }
            Ok(())
        }
        fn push(&mut self) -> Option<()> {
            *self.stack.get_mut(self.depth)? = Some((self.current.get(), 0));
            self.depth += 1;
            Some(())
        }
        fn top(&mut self) -> Option<&mut (&'b Value, usize)> {
            self.stack[self.depth.checked_sub(1)?].as_mut()
        }
        fn pop(&mut self, len: impl FnOnce(&Value) -> Option<usize>) -> Option<()> {
            let (value, visited) = *self.top()?;
            self.depth -= 1;
            (len(value) == Some(visited)).then_some(())
        }
    }
    impl Formatter for Match<'_, '_> {
        fn begin_object<W: io::Write + ?Sized>(&mut self, _: &mut W) -> io::Result<()> {
            self.visit(|cursor| {
                cursor.current.get().as_object()?;
                cursor.push()
            })
        }
        fn end_object<W: io::Write + ?Sized>(&mut self, _: &mut W) -> io::Result<()> {
            self.visit(|cursor| cursor.pop(|value| value.as_object().map(|v| v.len())))
        }
        fn begin_object_key<W: io::Write + ?Sized>(
            &mut self,
            _: &mut W,
            _: bool,
        ) -> io::Result<()> {
            self.visit(|cursor| {
                cursor.in_key = true;
                cursor.top()?.1 += 1;
                Some(())
            })
        }
        fn end_object_key<W: io::Write + ?Sized>(&mut self, _: &mut W) -> io::Result<()> {
            self.visit(|cursor| {
                cursor.in_key = false;
                let (map, _) = *cursor.top()?;
                let key = std::str::from_utf8(&cursor.key[..cursor.text]).ok()?;
                cursor.current.set(map.get(key)?);
                Some(())
            })
        }
        fn begin_object_value<W: io::Write + ?Sized>(&mut self, _: &mut W) -> io::Result<()> {
            Ok(())
        }
        fn begin_array<W: io::Write + ?Sized>(&mut self, _: &mut W) -> io::Result<()> {
            self.visit(|cursor| {
                cursor.current.get().as_array()?;
                cursor.push()
            })
        }
        fn end_array<W: io::Write + ?Sized>(&mut self, _: &mut W) -> io::Result<()> {
            self.visit(|cursor| cursor.pop(|value| value.as_array().map(Vec::len)))
        }
        fn begin_array_value<W: io::Write + ?Sized>(
            &mut self,
            _: &mut W,
            _: bool,
        ) -> io::Result<()> {
            self.visit(|cursor| {
                let (list, next) = cursor.top()?;
                let value = (*list).get(*next)?;
                *next += 1;
                cursor.current.set(value);
                Some(())
            })
        }
        fn begin_string<W: io::Write + ?Sized>(&mut self, _: &mut W) -> io::Result<()> {
            self.text = 0;
            Ok(())
        }
        fn end_string<W: io::Write + ?Sized>(&mut self, _: &mut W) -> io::Result<()> {
            self.visit(|cursor| {
                (cursor.in_key || cursor.current.get().as_str()?.len() == cursor.text).then_some(())
            })
        }
        fn write_string_fragment<W: io::Write + ?Sized>(
            &mut self,
            _: &mut W,
            fragment: &str,
        ) -> io::Result<()> {
            self.visit(|cursor| {
                let end = cursor.text.checked_add(fragment.len())?;
                if cursor.in_key {
                    cursor
                        .key
                        .get_mut(cursor.text..end)?
                        .copy_from_slice(fragment.as_bytes());
                } else if cursor
                    .current
                    .get()
                    .as_str()?
                    .as_bytes()
                    .get(cursor.text..end)
                    != Some(fragment.as_bytes())
                {
                    return None;
                }
                cursor.text = end;
                Some(())
            })
        }
        fn write_char_escape<W: io::Write + ?Sized>(
            &mut self,
            writer: &mut W,
            escape: CharEscape,
        ) -> io::Result<()> {
            let character = match escape {
                CharEscape::Quote => '"',
                CharEscape::ReverseSolidus => '\\',
                CharEscape::Solidus => '/',
                CharEscape::Backspace => '\x08',
                CharEscape::FormFeed => '\x0c',
                CharEscape::LineFeed => '\n',
                CharEscape::CarriageReturn => '\r',
                CharEscape::Tab => '\t',
                CharEscape::AsciiControl(byte) => char::from(byte),
            };
            self.write_string_fragment(writer, character.encode_utf8(&mut [0; 4]))
        }
    }

    let current = Cell::new(expected);
    let matched = Cell::new(true);
    typed
        .serialize(&mut serde_json::Serializer::with_formatter(
            Scalar {
                current: &current,
                matched: &matched,
            },
            Match {
                current: &current,
                matched: &matched,
                stack: [None; 128],
                depth: 0,
                key: [0; 256],
                in_key: false,
                text: 0,
            },
        ))
        .is_ok()
        && matched.get()
}

fn is_builtin(row: &LibraryImport) -> bool {
    row.package_source.is_none()
        && row.reference_owner.is_none()
        && row.callables.first().is_some_and(|reference| {
            matches!(
                reference.implementation,
                blueprint_definition::function_library::ImplementationRef::Builtin { .. }
            )
        })
}

pub(super) struct CanonicalRequest<'a> {
    spec: &'a [u8],
    publication: &'a [u8],
    library: &'a [u8],
    function: &'a str,
}
impl<'a> CanonicalRequest<'a> {
    pub(super) fn read(
        spec: &'a str,
        reference: &'a str,
    ) -> Result<Option<Self>, ProjectCommandError> {
        let raw = raw_library::Raw::new(reference.as_bytes());
        let (Some(publication), Some(identity)) =
            (raw.field("implementation")?, raw.field("identity")?)
        else {
            return Ok(None);
        };
        let (Some(library), Some(function)) =
            (identity.field("library")?, identity.field("function_id")?)
        else {
            return Ok(None);
        };
        let Some(function) = function
            .bytes()
            .strip_prefix(b"\"")
            .and_then(|text| text.strip_suffix(b"\""))
            .filter(|text| !text.contains(&b'\\'))
            .and_then(|text| std::str::from_utf8(text).ok())
        else {
            return Ok(None);
        };
        Ok(Some(Self {
            spec: spec.as_bytes(),
            publication: publication.bytes(),
            library: library.bytes(),
            function,
        }))
    }

    pub(super) fn matches(&self, row: &LibraryImport) -> bool {
        if !is_builtin(row) {
            return false;
        }
        let retained = &row.callables[0];
        compact_matches(&retained.implementation, self.publication)
            && compact_matches(&retained.identity.library, self.library)
            && row
                .library
                .functions
                .iter()
                .any(|spec| self.function == spec.id)
            && row
                .callables
                .iter()
                .all(|reference| self.function != reference.identity.function_id)
            && compact_matches(&row.library, self.spec)
    }
}

pub(super) fn transition_matches(
    row: &LibraryImport,
    source: &Value,
    dest: &Value,
    reverse: bool,
) -> bool {
    if !is_builtin(row)
        || !value_matches(row, source)
        || dest.as_object().map(|fields| fields.len())
            != source.as_object().map(|fields| fields.len())
        || !value_matches(&row.id, &dest["id"])
        || !value_matches(&row.library, &dest["library"])
        || dest.get("package_source") != Some(&Value::Null)
        || dest.get("reference_owner").is_some()
    {
        return false;
    }
    let (Some(old), Some(new)) = (source["callables"].as_array(), dest["callables"].as_array())
    else {
        return false;
    };
    let (short, long) = if reverse { (new, old) } else { (old, new) };
    let Some(appended) = long.last() else {
        return false;
    };
    let retained = &row.callables[0];
    short.len().checked_add(1) == Some(long.len())
        && long.starts_with(short)
        && value_matches(&retained.implementation, &appended["implementation"])
        && value_matches(&retained.identity.library, &appended["identity"]["library"])
        && appended["identity"]["function_id"]
            .as_str()
            .is_some_and(|id| {
                row.library.functions.iter().any(|spec| id == spec.id)
                    && short
                        .iter()
                        .all(|reference| reference["identity"]["function_id"].as_str() != Some(id))
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_typed_fields_across_value_order_and_rejects_physical_changes() {
        #[derive(Serialize)]
        struct Fixture<'a> {
            z_label: &'a str,
            a_values: [f64; 2],
        }
        let row = Fixture {
            z_label: "字\t\n\\",
            a_values: [-0.0, 1.0],
        };
        let expected = serde_json::to_value(&row).unwrap();
        assert!(value_matches(&row, &expected));
        assert!(compact_matches(&row, &serde_json::to_vec(&row).unwrap()));

        let mut changed = expected;
        changed["a_values"][0] = serde_json::json!(0.0);
        assert!(!value_matches(&row, &changed));
        changed["a_values"][0] = serde_json::json!(-0.0);
        changed["extra"] = Value::Null;
        assert!(!value_matches(&row, &changed));
    }
}

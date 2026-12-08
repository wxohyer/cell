//! Independent oracles preserve the previous parser/matcher/cascade rules.
use super::super::{DefaultThemeTokens, ResolvedStyle, Selector, StyleRule, StyleSource, strip_comments};
use super::*;
use crate::UiDocument;
use std::collections::BTreeMap;

fn old_selector(source: &str) -> Result<Selector, DeclarativeError> {
    let source = source.trim();
    if source.is_empty() {
        return Err(DeclarativeError::Css("empty selector".into()));
    }
    if source.chars().any(char::is_whitespace) {
        return Err(DeclarativeError::Css(format!(
            "MVP selectors cannot contain descendants: '{source}'"
        )));
    }
    let (mut tag, mut id, mut classes) = (None, None, Vec::new());
    let bytes = source.as_bytes();
    let mut cursor = 0;
    while cursor < bytes.len() && !matches!(bytes[cursor], b'.' | b'#') {
        cursor += 1;
    }
    if cursor > 0 && &source[..cursor] != "*" {
        tag = Some(source[..cursor].to_owned());
    }
    while cursor < bytes.len() {
        let marker = bytes[cursor];
        cursor += 1;
        let start = cursor;
        while cursor < bytes.len() && !matches!(bytes[cursor], b'.' | b'#') {
            cursor += 1;
        }
        if start == cursor {
            return Err(DeclarativeError::Css(format!(
                "invalid selector '{source}'"
            )));
        }
        let value = source[start..cursor].to_owned();
        if marker == b'#' {
            if id.replace(value).is_some() {
                return Err(DeclarativeError::Css(format!(
                    "selector '{source}' contains more than one id"
                )));
            }
        } else {
            classes.push(value);
        }
    }
    Ok(Selector { tag, id, classes })
}
fn old_declarations(source: &str) -> Result<BTreeMap<String, String>, DeclarativeError> {
    let mut result = BTreeMap::new();
    for declaration in source.split(';') {
        let declaration = declaration.trim();
        if declaration.is_empty() {
            continue;
        }
        let Some((key, value)) = declaration.split_once(':') else {
            return Err(DeclarativeError::Css(format!(
                "invalid declaration '{declaration}'"
            )));
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        if key.is_empty() || value.is_empty() {
            return Err(DeclarativeError::Css(format!(
                "invalid declaration '{declaration}'"
            )));
        }
        result.insert(key, value.to_owned());
    }
    Ok(result)
}
fn old_parse(source: &str) -> Result<StyleSheet, DeclarativeError> {
    let source = strip_comments(source)?;
    let mut rest = source.as_str();
    let mut rules = Vec::new();
    while !rest.trim().is_empty() {
        let Some(open) = rest.find('{') else {
            return Err(DeclarativeError::Css("missing '{'".into()));
        };
        let Some(close) = rest[open + 1..].find('}') else {
            return Err(DeclarativeError::Css("missing '}'".into()));
        };
        let close = open + 1 + close;
        let declarations = old_declarations(&rest[open + 1..close])?;
        for selector in rest[..open].trim().split(',') {
            rules.push(StyleRule {
                selector: old_selector(selector)?,
                declarations: declarations.clone(),
                order: rules.len(),
            });
        }
        rest = &rest[close + 1..];
    }
    Ok(StyleSheet { rules })
}
fn old_matches(selector: &Selector, element: &UiElement) -> bool {
    if selector
        .tag
        .as_ref()
        .is_some_and(|tag| !tag.eq_ignore_ascii_case(&element.tag))
    {
        return false;
    }
    if selector
        .id
        .as_ref()
        .is_some_and(|id| element.id() != Some(id.as_str()))
    {
        return false;
    }
    let classes = element.classes().collect::<Vec<_>>();
    selector
        .classes
        .iter()
        .all(|class| classes.iter().any(|candidate| *candidate == class))
}
fn old_resolve(sheet: &StyleSheet, element: &UiElement) -> Result<ResolvedStyle, DeclarativeError> {
    let mut matches = sheet
        .rules
        .iter()
        .filter(|r| old_matches(&r.selector, element))
        .collect::<Vec<_>>();
    matches.sort_by_key(|r| (r.selector.specificity(), r.order));
    let mut properties = BTreeMap::new();
    for rule in matches {
        properties.extend(rule.declarations.clone());
    }
    if let Some(inline) = element.attribute("style") {
        properties.extend(old_declarations(inline)?);
    }
    ResolvedStyle::from_sources(
        properties
            .into_iter()
            .map(|(k, v)| (k, StyleSource::parse(&v)))
            .collect(),
        &DefaultThemeTokens,
    )
}
fn parsed_dump(
    sheet: &StyleSheet,
) -> Vec<(
    Option<String>,
    Option<String>,
    Vec<String>,
    BTreeMap<String, String>,
    usize,
)> {
    sheet
        .rules
        .iter()
        .map(|r| {
            (
                r.selector.tag.clone(),
                r.selector.id.clone(),
                r.selector.classes.clone(),
                r.declarations.clone(),
                r.order,
            )
        })
        .collect()
}

#[test]
fn shared_grammar_matches_old_parser_and_exact_error_order() {
    let sources = [
        "",
        " /* empty */ \n",
        "Label{color:red}",
        "Label.a.a,#same.b{ COLOR:red;color:blue;width:1 }",
        "L/*gap*/abel.a/*gap*/.b { co/*gap*/lor: token(/*gap*/color.text); x:a:b; }",
        "\u{2003}Label\u{2003}{ \u{2003}color\u{2003}:\u{2003}red\u{2003} }",
        "*{x:a} *.a{ y:b } .中文#编号{z:1}",
        "Label",
        "Label {",
        "{}",
        "Label, {color:red}",
        ".{x:1}",
        "a..b{x:1}",
        "a#x#y{x:1}",
        "a b{x:1}",
        "a\u{2003}b{x:1}",
        "a{x}",
        "a{:x}",
        "a{x:}",
        "a{x:1} trailing",
        "a{x:1} /*unterminated",
        "/*a/*b*/ Label{x:1}",
        "Label { style: /* comment with } ; , */ value; }",
        "a{bad}#{x:1}",
        "a..b{bad}",
    ];
    for source in sources {
        let old = old_parse(source);
        let new = StyleSheet::parse(source);
        let shape = StyleSheet::authoring_parse_shape(source);
        match (old, new, shape) {
            (Ok(old), Ok(new), Ok(shape)) => {
                assert_eq!(parsed_dump(&old), parsed_dump(&new), "{source:?}");
                let retained = new.authoring_shape().unwrap();
                assert_eq!(shape.rules, retained.rules, "{source:?}");
                assert_eq!(shape.selector_atoms, retained.selector_atoms, "{source:?}");
                assert_eq!(
                    shape.selector_owned_text_bytes, retained.selector_owned_text_bytes,
                    "{source:?}"
                );
                assert!(shape.expanded_declarations.entries >= retained.declarations.entries);
                assert!(shape.expanded_declarations.key_bytes >= retained.declarations.key_bytes);
            }
            (Err(old), Err(new), Err(shape)) => {
                assert_eq!(old.to_string(), new.to_string(), "{source:?}");
                assert_eq!(old.to_string(), shape.to_string(), "{source:?}");
            }
            (old, new, shape) => {
                panic!("acceptance differs for {source:?}: {old:?} / {new:?} / {shape:?}")
            }
        }
    }
}

#[test]
fn borrowed_matcher_and_resolve_preserve_classes_case_specificity_and_inline() {
    let sheet=StyleSheet::parse("*{x:0;color:red} Label{ x:1 } .a{ x:2 } .a.a{ x:3 } #same{ x:4 } Label#same.a.b{ x:5 } .missing{ x:6 } label.a{ y:yes }").unwrap();
    for tag in ["Label", "label", "Button"] {
        for id in ["same", "other", ""] {
            for classes in ["", "a", "a a", "a b", " a\tb \na ", "A b", "a\u{2003}b"] {
                let element = UiElement {
                    tag: tag.into(),
                    attributes: BTreeMap::from([
                        ("id".into(), id.into()),
                        ("class".into(), classes.into()),
                        ("style".into(), "z: inline; x:7;x:8".into()),
                    ]),
                    children: Vec::new(),
                    text: String::new(),
                    source_key: None,
                };
                for rule in &sheet.rules {
                    assert_eq!(
                        old_matches(&rule.selector, &element),
                        rule.selector.matches(&element),
                        "{tag}/{id}/{classes:?}"
                    );
                }
                assert_eq!(
                    old_resolve(&sheet, &element).unwrap(),
                    sheet.resolve(&element).unwrap()
                );
                let shape = sheet.authoring_resolve_shape(&element).unwrap();
                let expected = sheet
                    .rules
                    .iter()
                    .filter(|r| old_matches(&r.selector, &element))
                    .collect::<Vec<_>>();
                assert_eq!(shape.matched_rules, expected.len() as u64);
                assert_eq!(
                    shape.declaration_clones.entries,
                    expected
                        .iter()
                        .map(|r| r.declarations.len() as u64)
                        .sum::<u64>()
                );
                assert_eq!(shape.work.rules_visited, sheet.rules.len() as u64);
                assert_eq!(shape.inline_declarations.entries, 3);
                assert!(
                    shape.cascade_upper.entries
                        >= sheet.resolve(&element).unwrap().properties().len() as u64
                );
            }
        }
    }
}

#[test]
fn raw_shapes_keep_overwritten_clones_tokens_and_native_maps_separate_from_work() {
    let source = "Label, .a { COLOR:red; color:token(color.text); width:10; } .none{x:bad}";
    let sheet = StyleSheet::parse(source).unwrap();
    let parsed = StyleSheet::authoring_parse_shape(source).unwrap();
    assert_eq!(parsed.block_declarations.entries, 4);
    assert_eq!(parsed.expanded_declarations.entries, 7);
    assert_eq!(sheet.authoring_shape().unwrap().declarations.entries, 5);
    let doc =
        UiDocument::parse("<Label class='a a' style='color:blue; color:token(color.accent);' />")
            .unwrap();
    let shape = sheet.authoring_resolve_shape(&doc.root).unwrap();
    assert_eq!(shape.matched_rules, 2);
    assert_eq!(shape.declaration_clones.maps, 2);
    assert_eq!(shape.declaration_clones.entries, 4);
    assert_eq!(shape.inline_declarations.entries, 2);
    assert_eq!(shape.source_token_count_upper, 3);
    assert!(
        shape.declaration_clones.clone_staged_bytes_upper().unwrap()
            > shape.declaration_clones.key_bytes + shape.declaration_clones.value_bytes
    );
    let mut extra = doc.root.clone();
    extra
        .attributes
        .insert("class".into(), format!("a a {}", "unused".repeat(100)));
    let wider = sheet.authoring_resolve_shape(&extra).unwrap();
    assert_eq!(shape.declaration_clones, wider.declaration_clones);
    assert_eq!(
        shape.matched_rule_pointer_bytes,
        wider.matched_rule_pointer_bytes
    );
    assert!(wider.work.class_scan_bytes_upper > shape.work.class_scan_bytes_upper);
    // Inline comments were never stripped by the original resolver.
    extra
        .attributes
        .insert("style".into(), "/*x*/COLOR:red".into());
    assert_eq!(
        old_resolve(&sheet, &extra).unwrap(),
        sheet.resolve(&extra).unwrap()
    );
    assert!(sheet.authoring_resolve_shape(&extra).is_ok());
}

#[test]
fn prospective_and_parsed_selection_match_real_cascade_including_generated_heads() {
    let rules = [
        " L/* join */Abel#entry,Visibility { color: #112233; }",
        "#/* joined */entry.card.card, .数学 { color: #112233; }",
        "LEFT,Top,Visibility { color: #112233; }",
        "* { color: #112233; }",
        "totally-different { color: #112233; }",
    ];
    for source in rules {
        let parsed = StyleSheet::parse(source);
        for (tag, id, classes) in [
            ("Label", "entry", " other\tcard "),
            ("Left", "", ""),
            ("Visibility", "", ""),
            ("Label", "no-match", "数学"),
        ] {
            let raw = StyleSheet::authoring_source_may_match_fields(source, tag, id, classes);
            let Ok(sheet) = &parsed else {
                assert!(raw.is_err());
                continue;
            };
            let mut element = super::UiElement {
                tag: tag.into(),
                attributes: Default::default(),
                text: String::new(),
                children: Vec::new(),
                source_key: None,
            };
            if !id.is_empty() {
                element.attributes.insert("id".into(), id.into());
            }
            if !classes.is_empty() {
                element.attributes.insert("class".into(), classes.into());
            }
            let selected = sheet.resolve(&element).unwrap().get("color").is_some();
            assert_eq!(raw.unwrap(), selected);
            assert_eq!(sheet.authoring_may_match_fields(tag, id, classes), selected);
        }
    }
    assert!(
        StyleSheet::authoring_source_may_match_fields(
            "* {x:1} .broken {no-colon}",
            "Label",
            "",
            ""
        )
        .is_err()
    );
}

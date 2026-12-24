//! Syntax definitions and styles given on the command line.

mod common;

use common::{isolated_command, temp_path};
use std::fs;
use std::path::Path;
use std::process::Output;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/highlighting");

fn run(args: &[&str]) -> Output {
    isolated_command(Path::new(FIXTURES))
        .current_dir(FIXTURES)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn definitions_give_the_tokens_that_pandoc_gives() {
    for format in ["html", "latex", "ansi"] {
        let output = run(&[
            "mock.md",
            "-t",
            format,
            "--syntax-definition=mock.xml",
            "--syntax-highlighting=tango",
        ]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let expected = fs::read_to_string(format!("{FIXTURES}/pandoc-3.14.{format}")).unwrap();
        let expected = expected.replace("\r\n", "\n");
        let written = String::from_utf8(output.stdout).unwrap();
        assert!(written == expected, "{format}: {written}");
    }
}

#[test]
fn every_kind_of_token_has_its_own_mark() {
    let output = run(&["tokens.md", "-t", "latex", "--syntax-definition=tokens.xml"]);
    let text = String::from_utf8(output.stdout).unwrap();
    for name in fs::read_to_string(format!("{FIXTURES}/tokens.md"))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix('@')?.strip_suffix(';'))
    {
        let kind = if name == "Others" { "Other" } else { name };
        assert!(
            text.contains(&format!("\\{kind}Tok{{@{name};}}")),
            "{name}: {text}"
        );
    }
}

#[test]
fn hostile_definitions_end_with_an_error_or_a_bounded_result() {
    let home = temp_path("definitions");
    fs::create_dir_all(&home).unwrap();
    let definition = |doctype: &str, rules: &str| {
        format!(
            "{doctype}<language name=\"x\" extensions=\"*.x\"><highlighting><contexts>\
             <context name=\"a\" attribute=\"A\">{rules}</context>\
             <context name=\"b\" attribute=\"A\" fallthroughContext=\"a\"><IncludeRules context=\"b\"/></context>\
             </contexts><itemDatas><itemData name=\"A\" defStyleNum=\"dsString\"/></itemDatas>\
             </highlighting></language>"
        )
    };
    let mut entities = String::from("<!DOCTYPE language [<!ENTITY e0 \"aaaaaaaaaa\">");
    for level in 1..12 {
        let previous = format!("&e{};", level - 1).repeat(10);
        entities.push_str(&format!("<!ENTITY e{level} \"{previous}\">"));
    }
    entities.push_str("]>");
    let cases = [
        (definition("", "<RegExpr String=\"(a+)+$\"/>"), true),
        (
            definition(
                "",
                "<RegExpr String=\"(?=a)\" lookAhead=\"1\" context=\"b\"/>",
            ),
            true,
        ),
        (
            definition(
                "",
                "<StringDetect String=\"a\" lookAhead=\"1\" context=\"b\"/>",
            ),
            true,
        ),
        (
            definition(
                "",
                "<StringDetect String=\"a\" lookAhead=\"1\" context=\"#stay\"/>",
            ),
            true,
        ),
        (
            definition(
                "",
                "<IncludeRules context=\"a\"/><StringDetect String=\"\"/>",
            ),
            true,
        ),
        (definition("", "<RegExpr String=\"(\"/>"), false),
        (definition("", "<Nonesuch/>"), false),
        (
            definition(&entities, "<StringDetect String=\"&e11;\"/>"),
            false,
        ),
        (
            definition(
                "<!DOCTYPE language [<!ENTITY a \"&a;\">]>",
                "<StringDetect String=\"&a;\"/>",
            ),
            false,
        ),
        ("<language".to_owned(), false),
        (String::new(), false),
    ];
    let code = format!("~~~ x\n{}!\n~~~\n", "a".repeat(2_000));
    fs::write(home.join("code.md"), code).unwrap();
    for (index, (xml, succeeds)) in cases.iter().enumerate() {
        fs::write(home.join("x.xml"), xml).unwrap();
        let output = isolated_command(&home)
            .current_dir(&home)
            .args(["code.md", "--syntax-definition=x.xml"])
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            *succeeds,
            "{index}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn large_definitions_take_time_in_proportion() {
    let home = temp_path("large-definitions");
    fs::create_dir_all(&home).unwrap();
    let definition = |doctype: &str, list: &str, rules: &str| {
        format!(
            "{doctype}<language name=\"x\" extensions=\"*.x\"><highlighting>{list}<contexts>\
             <context name=\"a\" attribute=\"A\">{rules}</context>\
             <context name=\"b\" attribute=\"A\"><RegExpr dynamic=\"true\" context=\"#pop\" \
             String=\"%1{{500}}(a|b|c){{300}}{{3}}\"/><RegExpr String=\".\" context=\"#pop\"/>\
             </context></contexts><itemDatas><itemData name=\"A\" defStyleNum=\"dsString\"/>\
             <itemData name=\"K\" defStyleNum=\"dsKeyword\"/>\
             </itemDatas></highlighting></language>"
        )
    };
    let mut entities = String::from("<!DOCTYPE language [<!ENTITY e0 \"\">");
    for level in 1..12 {
        let previous = format!("&e{};", level - 1).repeat(30);
        entities.push_str(&format!("<!ENTITY e{level} \"{previous}\">"));
    }
    entities.push_str("]>");
    let items = (0..20_000)
        .map(|index| format!("<item>K{index}</item>"))
        .collect::<String>();
    let list = format!("<list name=\"k\">{items}</list>");
    let cases = [
        (
            definition(&entities, "", "<StringDetect String=\"&e11;\"/>"),
            false,
        ),
        (
            definition(
                "",
                &list,
                "<keyword String=\"k\" insensitive=\"true\" attribute=\"K\"/>",
            ),
            true,
        ),
        (
            definition("", "", "<RegExpr String=\"([ab])\" context=\"b\"/>"),
            true,
        ),
        (
            definition("", "", "<RegExpr String=\"[a-z]*[0-9]\"/>"),
            true,
        ),
    ];
    // Patterns from 3,000 different words are no reason to give up.
    let words = definition("", "", "<RegExpr String=\"([a-z0-9]+);\" context=\"c\"/>").replace(
        "</contexts>",
        "<context name=\"c\" attribute=\"A\" lineEndContext=\"#pop\">\
         <RegExpr dynamic=\"true\" String=\"%1=\"/></context></contexts>",
    );
    fs::write(home.join("x.xml"), words).unwrap();
    let code = (0..3_000)
        .map(|index| format!("w{index}; w{index}=1\n"))
        .collect::<String>();
    fs::write(home.join("code.md"), format!("~~~ x\n{code}~~~\n")).unwrap();
    let output = isolated_command(&home)
        .current_dir(&home)
        .args(["code.md", "--syntax-definition=x.xml"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let line = "ab k1 k! ".repeat(1_000);
    let code = format!("~~~ x\n{}~~~\n", format!("{line}\n").repeat(4));
    fs::write(home.join("code.md"), code).unwrap();
    let start = std::time::Instant::now();
    for (index, (xml, succeeds)) in cases.iter().enumerate() {
        fs::write(home.join("x.xml"), xml).unwrap();
        let output = isolated_command(&home)
            .current_dir(&home)
            .args(["code.md", "--syntax-definition=x.xml"])
            .output()
            .unwrap();
        assert_eq!(output.status.success(), *succeeds, "{index}");
        if index == 1 {
            let html = String::from_utf8_lossy(&output.stdout);
            assert!(html.contains("<span class=\"kw\">k1</span>"));
        }
    }
    let elapsed = start.elapsed();
    assert!(elapsed.as_secs() < 60, "{elapsed:?}");
    fs::remove_dir_all(home).unwrap();
}

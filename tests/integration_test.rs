// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for the tac binary — AAA pattern.

use std::io::Write;
use std::process::{Command, Stdio};

fn tac(args: &[&str], input: &[u8]) -> (Vec<u8>, i32, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tac"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn tac");
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.stdout,
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn reverses_lines() {
    // Arrange
    let input = b"one\ntwo\nthree\n";
    // Act
    let (out, rc, _) = tac(&[], input);
    // Assert
    assert_eq!(rc, 0);
    assert_eq!(out, b"three\ntwo\none\n");
}

#[test]
fn tail_without_separator_comes_first() {
    // Arrange
    let input = b"one\ntwo\nthree";
    // Act
    let (out, rc, _) = tac(&[], input);
    // Assert
    assert_eq!(rc, 0);
    assert_eq!(out, b"threetwo\none\n");
}

#[test]
fn before_flag_attaches_separator_forward() {
    // Arrange
    let input = b"a\nb\n";
    // Act
    let (out, _, _) = tac(&["-b"], input);
    // Assert — separator leads each following record
    assert_eq!(out, b"\n\nba");
}

#[test]
fn custom_separator_string() {
    // Arrange
    let input = b"aXbXcX";
    // Act
    let (out, _, _) = tac(&["-s", "X"], input);
    // Assert
    assert_eq!(out, b"cXbXaX");
}

#[test]
fn empty_separator_means_nul() {
    // Arrange
    let input = b"ab\x00cd";
    // Act
    let (out, _, _) = tac(&["-s", ""], input);
    // Assert — empty -s splits on NUL bytes
    assert_eq!(out, b"cdab\x00");
}

#[test]
fn regex_separator_backward_semantics() {
    // Arrange — '[a-z]+' on all-lowercase input: GNU backward search
    // picks the rightmost-start match, splitting per character.
    let input = b"abc";
    // Act
    let (out, _, _) = tac(&["-r", "-s", "[a-z]+"], input);
    // Assert — every char is a separator; records reverse fully
    assert_eq!(out, b"cba");
}

#[test]
fn regex_gnu_syntax_alternation() {
    // Arrange — bare | is literal in GNU syntax; \| is alternation
    let input = b"xab";
    // Act
    let (out_lit, _, _) = tac(&["-r", "-s", "a|b"], input);
    let (out_alt, _, _) = tac(&["-r", "-s", "a\\|b"], input);
    // Assert
    assert_eq!(out_lit, b"xab"); // literal "a|b" not present
    assert_eq!(out_alt, b"bxa"); // 'a' and 'b' are separators
}

#[test]
fn missing_file_reports_error() {
    // Arrange & Act
    let out = Command::new(env!("CARGO_BIN_EXE_tac"))
        .arg("/definitely/not/here")
        .output()
        .unwrap();
    // Assert
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("failed to open '/definitely/not/here' for reading"));
}

#[test]
fn invalid_regex_is_an_error() {
    // Arrange & Act
    let (_, rc, err) = tac(&["-r", "-s", "["], b"data");
    // Assert
    assert_eq!(rc, 1);
    assert!(err.contains("Invalid regular expression"));
}

#[test]
fn empty_regex_separator_is_an_error() {
    // Arrange & Act
    let (_, rc, err) = tac(&["-r", "-s", ""], b"data");
    // Assert
    assert_eq!(rc, 1);
    assert!(err.contains("separator cannot be empty"));
}

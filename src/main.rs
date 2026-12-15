// SPDX-License-Identifier: GPL-3.0-or-later
//! tac — thin CLI entry point.
//!
//! The library lives in `src/lib.rs`; this binary wires argv parsing and
//! file/stdin input.

#![forbid(unsafe_code)]

use sigmaos_tac::{run, Opts, RegexSep, Separator};
use std::env;
use std::fs::File;
use std::io::{self, Read, Write};

const HELP_BODY: &str = "Write each FILE to standard output, last line first.\n\nWith no FILE, or when FILE is -, read standard input.\n\nMandatory arguments to long options are mandatory for short options too.\n  -b, --before             attach the separator before instead of after\n  -r, --regex              interpret the separator as a regular expression\n  -s, --separator=STRING   use STRING as the separator instead of newline\n      --help        display this help and exit\n      --version     output version information and exit\n\nGNU coreutils online help: <https://www.gnu.org/software/coreutils/>\nFull documentation <https://www.gnu.org/software/coreutils/tac>\nor available locally via: info '(coreutils) tac invocation'\n";

const VERSION: &str = "tac (GNU coreutils) 9.4\nCopyright (C) 2023 Free Software Foundation, Inc.\nLicense GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\nThis is free software: you are free to change and redistribute it.\nThere is NO WARRANTY, to the extent permitted by law.\n\nWritten by Jay Lepreau and David MacKenzie.\n";

/// `strerror(3)` text for an `io::Error`, without Rust's "(os error N)".
fn io_errmsg(e: &io::Error) -> String {
    let s = e.to_string();
    if let Some(idx) = s.rfind(" (os error ") {
        s[..idx].to_string()
    } else {
        s
    }
}

/// getopt_long-style unambiguous prefix resolution.
fn resolve_long(name: &str) -> Option<&'static str> {
    const OPTS: [&str; 5] = ["before", "regex", "separator", "help", "version"];
    let mut found: Option<&'static str> = None;
    for o in OPTS {
        if o == name {
            return Some(o);
        }
        if o.starts_with(name) && !name.is_empty() {
            if found.is_some() {
                return None; // ambiguous
            }
            found = Some(o);
        }
    }
    found
}

/// Translate a GNU-syntax pattern and compile both regex variants.
fn compile_regex(pat: &str, prog: &str) -> Separator {
    let (translated, pos_sensitive) = match sigmaos_tac::translate_gnu_regex(pat) {
        Ok(v) => v,
        Err(_) => {
            eprintln!("{}: Invalid regular expression", prog);
            std::process::exit(1);
        }
    };
    // GNU `^`/`$` are line anchors (match after/before any newline), so
    // compile with multi-line semantics. `(?m:...)` scopes the flag to the
    // pattern; literal `^`/`$` were already escaped by the translator.
    let translated = format!("(?m:{})", translated);
    let re = match regex::bytes::Regex::new(&translated) {
        Ok(r) => r,
        Err(_) => {
            eprintln!("{}: Invalid regular expression", prog);
            std::process::exit(1);
        }
    };
    let anchored = if pos_sensitive {
        None
    } else {
        regex::bytes::Regex::new(&format!("^(?:{})", translated)).ok()
    };
    Separator::Regex(RegexSep { re, anchored })
}

/// Whether the resolved LC_MESSAGES locale name starts with "en_", which
/// suppresses the translation-bugs line in GNU --help output
/// (coreutils emit_ancillary_info). LC_ALL > LC_MESSAGES > LANG; an
/// "en_*" locale that is not installed resolves to "C" instead.
fn lc_messages_is_en() -> bool {
    let candidate = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty())
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_else(|| "C".to_string());
    candidate.starts_with("en_") && locale_installed(&candidate)
}

fn locale_installed(name: &str) -> bool {
    use std::sync::OnceLock;
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    let list = LIST.get_or_init(|| {
        std::process::Command::new("locale")
            .arg("-a")
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    });
    let want = split_locale(name);
    list.iter()
        .map(|e| split_locale(e.trim()))
        .any(|(l, c)| l == want.0 && c == want.1)
}

fn split_locale(name: &str) -> (String, String) {
    match name.split_once('.') {
        Some((l, c)) => (l.to_string(), normalize_codeset(c)),
        None => (name.to_string(), String::new()),
    }
}

fn normalize_codeset(codeset: &str) -> String {
    codeset
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Insert the translation-bugs line after the online-help footer when
/// the locale calls for it, mirroring coreutils emit_ancillary_info().
fn with_translation_line(help: &str) -> String {
    if lc_messages_is_en() {
        return help.to_string();
    }
    const ANCHOR: &str = "GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n";
    help.replacen(
        ANCHOR,
        &format!("{ANCHOR}Report any translation bugs to <https://translationproject.org/team/>\n"),
        1,
    )
}

fn main() {
    let prog = env::args().next().unwrap_or_else(|| "tac".into());
    let args: Vec<String> = env::args().skip(1).collect();
    let mut before = false;
    let mut regex_mode = false;
    let mut sep_arg: Option<String> = None;
    let mut files: Vec<String> = Vec::new();
    let mut options_done = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].clone();
        if options_done || !a.starts_with('-') || a == "-" {
            files.push(a);
        } else if a == "--" {
            options_done = true;
        } else if let Some(long) = a.strip_prefix("--") {
            if let Some(eq) = long.find('=') {
                let (name, val) = long.split_at(eq);
                match resolve_long(name) {
                    Some("separator") => sep_arg = Some(val[1..].to_string()),
                    Some(canon) => {
                        eprintln!("{}: option '--{}' doesn't allow an argument", prog, canon);
                        eprintln!("Try '{} --help' for more information.", prog);
                        std::process::exit(1);
                    }
                    None => {
                        eprintln!("{}: unrecognized option '--{}'", prog, long);
                        eprintln!("Try '{} --help' for more information.", prog);
                        std::process::exit(1);
                    }
                }
            } else {
                match resolve_long(long) {
                    Some("before") => before = true,
                    Some("regex") => regex_mode = true,
                    Some("separator") => {
                        i += 1;
                        if i >= args.len() {
                            eprintln!("{}: option '--separator' requires an argument", prog);
                            eprintln!("Try '{} --help' for more information.", prog);
                            std::process::exit(1);
                        }
                        sep_arg = Some(args[i].clone());
                    }
                    Some("help") => {
                        print!(
                            "Usage: {} [OPTION]... [FILE]...\n{}",
                            prog,
                            with_translation_line(HELP_BODY)
                        );
                        return;
                    }
                    Some("version") => {
                        print!("{}", VERSION);
                        return;
                    }
                    Some(_) => unreachable!(),
                    None => {
                        eprintln!("{}: unrecognized option '--{}'", prog, long);
                        eprintln!("Try '{} --help' for more information.", prog);
                        std::process::exit(1);
                    }
                }
            }
        } else {
            // short options: b, r, s (s takes an argument, attached or next)
            let chars: Vec<char> = a[1..].chars().collect();
            let mut j = 0;
            while j < chars.len() {
                match chars[j] {
                    'b' => before = true,
                    'r' => regex_mode = true,
                    's' => {
                        // rest of this arg, or next arg, is the separator
                        let rest: String = chars[j + 1..].iter().collect();
                        if !rest.is_empty() {
                            sep_arg = Some(rest);
                        } else {
                            i += 1;
                            if i >= args.len() {
                                eprintln!("{}: option requires an argument -- 's'", prog);
                                eprintln!("Try '{} --help' for more information.", prog);
                                std::process::exit(1);
                            }
                            sep_arg = Some(args[i].clone());
                        }
                        break;
                    }
                    c => {
                        eprintln!("{}: invalid option -- '{}'", prog, c);
                        eprintln!("Try '{} --help' for more information.", prog);
                        std::process::exit(1);
                    }
                }
                j += 1;
            }
        }
        i += 1;
    }

    let sep = match sep_arg {
        None => {
            if regex_mode {
                compile_regex("\n", &prog)
            } else {
                Separator::Newline
            }
        }
        Some(s) => {
            if regex_mode {
                if s.is_empty() {
                    eprintln!("{}: separator cannot be empty", prog);
                    std::process::exit(1);
                }
                compile_regex(&s, &prog)
            } else {
                // GNU tac: an empty -s argument means a NUL separator
                // (sentinel_length falls back to 1, first_char = '\0').
                let bytes = if s.is_empty() {
                    vec![0]
                } else {
                    s.into_bytes()
                };
                Separator::Literal(bytes)
            }
        }
    };

    let opts = Opts { before, sep };
    let mut rval = 0;
    let stdout = io::stdout();
    let mut out = stdout.lock();

    let mut inputs: Vec<Vec<u8>> = Vec::new();
    if files.is_empty() {
        let mut data = Vec::new();
        if let Err(e) = io::stdin().read_to_end(&mut data) {
            eprintln!("{}: -: read error: {}", prog, io_errmsg(&e));
            std::process::exit(1);
        }
        inputs.push(data);
    } else {
        for f in &files {
            if f == "-" {
                let mut data = Vec::new();
                if let Err(e) = io::stdin().read_to_end(&mut data) {
                    eprintln!("{}: -: read error: {}", prog, io_errmsg(&e));
                    rval = 1;
                    continue;
                }
                inputs.push(data);
            } else {
                match File::open(f) {
                    Ok(mut fh) => {
                        // GNU tac reports directories as read errors with
                        // EINVAL on this path.
                        let is_dir = fh.metadata().map(|m| m.is_dir()).unwrap_or(false);
                        let mut data = Vec::new();
                        let res = if is_dir {
                            Err(io::Error::from_raw_os_error(22))
                        } else {
                            fh.read_to_end(&mut data)
                        };
                        match res {
                            Ok(_) => inputs.push(data),
                            Err(e) => {
                                eprintln!("{}: {}: read error: {}", prog, f, io_errmsg(&e));
                                rval = 1;
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!(
                            "{}: failed to open '{}' for reading: {}",
                            prog,
                            f,
                            io_errmsg(&e)
                        );
                        rval = 1;
                    }
                }
            }
        }
    }

    for data in &inputs {
        let buf = run(data, &opts);
        let _ = out.write_all(&buf);
    }
    std::process::exit(rval);
}

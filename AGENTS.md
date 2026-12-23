# AGENTS.md — SigmaOS-tac

## Build & Test

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

## Rules

- No unsafe code (`#![forbid(unsafe_code)]`).
- No hardcoded secrets — env vars or secret manager only.
- GPL-3.0-or-later. SigmaOS identity only.
- Single `main` branch; tests follow AAA pattern.
- Component manifest: `COMPONENT.toml`. Interconnect: `tools-sigmaos.sh`.
- NO DEMO & NO STUB — real working code only.
- Fidelity target: byte-identical observable behaviour vs the reference
  `tac` tool where applicable.

## Component notes

- GNU tac backward-scan semantics: records are found right-to-left; the
  separator match with the greatest start position (ending within the
  current bound) wins at each step. Applies to newline, literal `-s`,
  and `-r` regex separators alike.
- `-s ''` means a NUL-byte separator, not "no separator".
- `-r` uses GNU `re_compile_pattern` default syntax (NOT POSIX ERE):
  `\|`/`\(`/`\)` are the operators; bare `|()` are literal; `+`/`?`/`*`
  quantifiers; `\{\}` literal; `[:class:]` not special; `^`/`$` are
  line anchors; `.` excludes newline. `translate_gnu_regex` in lib.rs
  maps this to Rust `regex` syntax.

## Repository Skill

- Read `.agents/skills/sigmaos-tac-maintenance/SKILL.md` before changing code, tests, manifests, or documentation.
- Also load `~/.agents/skills/sigmaos-universal-component-maintenance/SKILL.md` (universal rules for all SigmaOS repos).
- Also load `~/.agents/skills/sigmaos-engineering-principles-extended/SKILL.md` (domain-specific rules).
- Also load `.agents/skills/sigmaos-debian-mint-parity/SKILL.md`, `.agents/skills/sigmaos-testing-and-verification/SKILL.md`, and `.agents/skills/sigmaos-docs-wiki-and-security/SKILL.md`.

# AI Coding Guidelines (Rust)

These guidelines apply to all AI-assisted code changes in this repository.

## Canonical Instruction Reference

Establish functionality from canonical reference prior to implementation

[Instruction Reference](https://mmix.cs.hm.edu/doc/instructions/)

## Truth

checksmix is written from first principles. Truth comes from the published
definition of MMIX, or from the fundamental principles of mathematics and
machine architecture, such as IEEE 754. `MMIX.md` documents our implementation
and its source language, which differs in parts from TAOCP Fascicle 1.

Another implementation is evidence, not truth, and so is our own past output. A
difference from one is a question, not necessarily a bug. A bug report must
indicate the truth that is violated.

Do not cite another implementation's source code as a reason for our
implementation. First state and understand each change in our own terms.

When faced with ambiguity or contradiction, discuss what should be done before
implementation.

## Workflow
1. Summarize current behavior and invariants before proposing edits.
2. **Ask each time** — `Cargo.toml` deps, cross-module or public-API refactors, file deletions,
   CI or release changes.
3. **Always ask** — merging to `main`, opening a PR, tags, force ops.

## Rust Style & Design
- Correctness first; then idiomatic, reviewable Rust.
- Prefer clarity over cleverness: small functions, early returns, shallow nesting.
- Keep diffs small and reviewable; avoid cosmetic churn.
- Do not include expository or 'my way' style comments.
- Do not include comments that focus on the change itself and lack suitable generality ('low overhead version', 'fully optimal version', etc.).
- Comments should document the code, not the change being made.
- Keep each source file under about 2,500 lines of non-test code; code review enforces it.

## Naming
- Naming must be semantic, not pattern-based.
- Avoid suffixes like `State`, `Context`, `Manager` unless there is a real contrast (e.g., `Config` vs `Runtime`, `Snapshot` vs `Live`).
- Do not use prefixes or suffixes as namespaces. If everything starts with or ends with `_name_`, nothing should.
- Rust is strongly typed; do not express type information through naming.

## Abstraction
- Abstract only when it removes duplication or encodes invariants.
- Prefer concrete domain types over generic wrappers.
- Avoid `unwrap`/`expect` outside of tests; truly-infallible uses with a justifying comment are acceptable.
- Use effective error handling patterns including `Result` and `Option`.

## Dependencies and Imports
- Prefer the standard library.
- Declare imports at the top of each module; keep them explicit and organized so dependencies are clear.

## Tests
- Test project behavior and contracts, not language or dependency internals.
- Avoid vacuous tests: removing or breaking target code must cause a test to fail.
- Unit tests must be hermetic: no network, no external files or assets.
- Integration tests may access external files.
- Add or update tests for every behavior change.

## Documentation
- Ship no wrong documentation. A change that makes a document untrue corrects it in
  the same pull request.
- Search `MMIX.md`, `README.md`, the man pages, the examples and the Emacs help in
  `contrib/` for every statement the change affects.

## MMIX source

- Write new `.mms` source in the canonical MMIXAL spelling: the base mnemonic,
  letting the assembler select the immediate opcode from the operand. One never
  writes `ADDI` or `JMPB` in source input to MMIXAL.
- Prefer `SET $X,imm` over `SETI $X,imm`. For a non-negative operand below
  `#10000` the two leave the same register state, and `SET` does it in one tetra
  instead of four. Reach for `SETI` only for a wider constant; `SET` rejects one.
  A negative literal is not interchangeable — `SET $X,-1` is an error,
  `SETI $X,-1` builds the full 64-bit value.
- Leave existing `SETI` and `*I` spellings alone. They assemble unchanged, and
  rewriting them churns the regression corpus and shifts every later address.
- Every mnemonic the assembler accepts belongs in
  `examples/all_instructions_test.mms`, in both operand forms where both exist.

## Completion Gates

Before marking work complete, run and report:

1. `cargo check`
2. `cargo fmt --check`
3. `cargo clippy --all-targets --all-features --no-deps -- -D warnings`
4. All tests pass (unit, doc, and integration)
5. `checksmix run examples/all_instructions_test.mms` prints `All tests passed!` and exits 0
6. `cargo check --lib --no-default-features --target wasm32-unknown-unknown`
7. `cargo test --no-default-features`

If a gate stays red after a genuine fix, stop and report the error.

## Commits
- Conventional Commits, signed, lower-case `type(scope): subject`, wrapped at
  80 columns.
- All commits land on a branch; `main` only fast-forwards.

## Release

All commits land on the branch; `main` only ever sees a fast-forward.

Two commits on a feature branch (`claude/<topic>`), landed together:

1. Add an `X.Y.Z` entry to `CHANGELOG.md`, its heading `X.Y.Z (YYYY-MM-DD)`
   as the file's first line, and commit — this is R, the release commit.
2. Tag R `X.Y.Z`, signed and annotated.
3. Bump `Cargo.toml` to `X.Y.(Z+1)`, run `cargo check` so `Cargo.lock`
   refreshes, and commit both as `chore: X.Y.(Z+1)` — this is S, staging the
   next release.
4. Open a pull request, then FF-merge into `main`; push `main`, then the tag —
   `deploy-crate` publishes on tag push and refuses a tag whose commit is not
   on `main`.
5. Delete the feature branch (local and remote).

The tag version equals the code version at the tagged commit.

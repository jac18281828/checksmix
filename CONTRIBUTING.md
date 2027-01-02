# Contributing to `checksmix`

Bug reports, fixes and features are all welcome.

## Make a pull request

1. Fork the repo and branch from `main`.
2. Add tests for anything that changes behavior.
3. Update the docs when you change what they describe.
4. Make the checks below pass.
5. Open the pull request.

Every commit in this repo is required to maintain linear history. Always rebase
your change, or we will rebase and force push it before merging. If the rebase
causes a merge conflict, it may block your change.

You don't have to change `CHANGELOG.md`. If you do, the maintainer will likely
rewrite your entry at release time.

## Run the checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

GitHub runs these and a few more on your pull request. Each push to `main` is
also tested on Linux Arm, macOS and Windows.

## Test your change

Check that each new test fails when you break the code it covers. Unit tests
must not use the network or read external files. Integration tests under
`tests/` may read files.

If you add a mnemonic, add it to `examples/all_instructions_test.mms`, in both
operand forms where both exist.

## Check the instruction reference

The [Instruction Reference](https://mmix.cs.hm.edu/doc/instructions/) defines
what each instruction does. Read it before you change an instruction, and cite
it in the pull request.

## Write your commits

Use [Conventional Commits](https://www.conventionalcommits.org) in lower case,
such as `fix(debugger): …`.

Please sign your commits. If you can't, say so in the pull request and the
maintainer will sign them for you; you stay their author.

## Match the style

Match the file you are in. Keep functions small, and choose names for what they
mean, without type or namespace affixes. Return `Result` or `Option` rather
than calling `unwrap` outside tests. Keep source files under about 2,500 lines
of non-test code.

In new `.mms` source, write the base mnemonic and let the assembler pick the
immediate opcode. Write `ADD`, not `ADDI`.

Ask in an issue before adding a dependency.

## Report a bug

Open an issue that says what you did, what you expected and what you got. If a
program assembles or runs wrong, include the smallest `.mms` that shows it and
the command you ran. A [playmmix](https://playmmix.2ad.com) share link works
too.

## Use an AI agent

Point your agent at `AGENTS.md`, which holds the conventions and checks it must
follow.

## License

`checksmix` is distributed under the BSD 3-Clause License (`LICENCE`). By
contributing you agree that your contributions are licensed under the same
terms.

# MMIX Instruction Quick Reference

MMIX is Knuth's 64-bit big-endian RISC machine. It has 256 general-purpose
registers (`$0`–`$255`), 32 special registers, byte-addressed memory and 32-bit
instructions.

Every operand is an MMIXAL expression (see [Expressions](#expressions)). A
constant in it takes one of these forms:

| Form | Example | Value |
| --- | --- | --- |
| Decimal | `SET $1,010` | 10; a leading `0` does not mean octal |
| Hexadecimal | `#1F` | 31 |
| Hexadecimal, checksmix extension | `0x1F` or `0X1F` | 31 |
| Character | `'é'` | `#E9`, the character's Unicode scalar value |

The apostrophe is written `'''`. Strings and character constants have no
escapes, so `"a\n"` is the three characters `a`, `\` and `n`.

## Memory access

MMIX rounds an address down to a multiple of the access width: 2 for a wyde, 4
for a tetra and 8 for an octa. `LDO` from address `#103` loads the
octabyte at `#100`. A misaligned access never traps or prints a diagnostic.

An instruction fetch is rounded the same way. After `GO` or `PUSHGO` to an
address that is not a multiple of 4, the instruction at the address below runs,
but the PC keeps the two low bits. They show up in the results of `GETA`, in
`rJ` after a call and in `rW` after an interrupt
([GO page](https://mmix.cs.hm.edu/doc/instructions/go.html)).

Loads, stores, `GO`, `PUSHGO`, `LDA` and the cache instructions also take a
two-operand form, which always assembles to one tetra:

- With a register, as in `LDO $X,$Y`, the offset is 0.
- With a pure value, as in `LDO $X,Data`, the operand is an address. The
  assembler picks a `GREG` base register and an offset from 0 to 255 that reach
  it.

The base comes from the `GREG`s earlier in the source that have a nonzero
initial value. If several are within reach, the largest value wins. If none is,
assembly fails with `no GREG before this instruction holds a base address 0 to
255 bytes below` and the address.

Among the immediate spellings, such as `LDOI`, only `LDAI` takes this form.

## Minimal assembly skeleton

```
        LOC     #100        % set load address to 0x100
        GREG    @           % allocate a base register (optional)
Main    SETL    $0,42       % your code here
        TRAP    0,Halt,0    % halt, exit code in $255
```

Execution starts at `Main`. Without a `Main` label it starts at the first item
in the source that assembles below `Data_Segment`, even if that item is data.

A program starts in this state:

- `$255` holds the entry address.
- `rG` is 255 minus the number of `GREG`s, and `rL` is 0.
- `$0` and `$1` are zero. MMIX passes argc and argv there, but the `checksmix`
  command line passes no arguments.
- `rK` is `#FFFFFFFFFFFFFFFF`, `rT` is `#8000000500000000`, `rTT` is
  `#8000000600000000` and `rV` is `#369C200400000000` (TAOCP Vol. 1
  Fascicle 1, p. 90).

`TRAP 0,Halt,0` ends the program with `$255` mod 256 as the exit status.
checksmix has no operating system to handle an interrupt, so an illegal or
privileged instruction stops the machine with a diagnostic and exit status 1.
This document says such an instruction halts.

If two statements assemble a byte at the same address, the loaded byte is their
XOR.

## Line structure

A line reads `LABEL STATEMENT IGNORE`:

```
Loop    ADD     $1,$1,1     count one more item
```

Here `Loop` is the label, `ADD $1,$1,1` the statement and the rest a comment.
[`tests/line_rules.rs`](tests/line_rules.rs) is the specification of these five
rules. The first three are Knuth's (*The Art of Computer Programming*, Volume 1,
Fascicle 1, §1.3.2′) and the last two are checksmix's own.

1. A line whose first nonblank character starts no name and is no ASCII digit or
   `:` is a comment, as are `// note`, `─────` and an indented `* note`.
   **Names**, below, says what starts a name. A `#` in column 1 can open a
   [line directive](#line-directives).
2. The statement ends at the first blank after its operands. The rest of the
   line is a comment, `;` included:
   `SET $1,5 load five; SET $2,6` sets only `$1`. An invisible character that
   hides code there is an error. Text that touches the statement, as in
   `HALT+3`, is an error too. After a label that has no operation, text that
   cannot be read as an operation or an operand is a comment, as in
   `Loop // top`.
3. A `;` straight after the operands, blanks allowed, starts another statement:
   `SET $1,5 ; SET $2,6` sets both, and `SET $1,5 ; load five` is an error. A
   `;` where a statement should start opens a comment.
4. An operator with blanks on both sides continues the expression:
   `SET $1,2 + 3` sets 5. `%` and `//` never do; after a blank they open a
   comment.
5. When rule 4 meets a name with words after it, a defined name is part of the
   expression and an undefined one opens a comment. Both warn, and parentheses
   settle it without a warning: `SET $1,(5 & Base) as planned`. A `(` that
   opens no complete expression opens a comment too, with a warning:
   `SET $1,5 - (see below)`. So does any other operator between blanks that no
   operand follows: `BYTE 1 + , 2`.

**Labels.** A label starts in column 1. An indented line has no label field, so
its first word must be an operation. An indented `Foo SET $1,2` is an error. A
label may stand alone on its line, but a label followed by a word that is not an
operation, as in `Foo bar`, is an error. A statement after `;` may have a label,
even on an indented line. A mnemonic may also start in column 1, where MMIXAL
would read it as a label.

**Names.** A name starts with a letter of any language, an emoji or `_`, and
goes on with those or digits: `döngü`, `循环` and `🎉x` are names. An emoji is a
character that shows as a colour picture, so a bare `❤` is no emoji and `❤️`,
which ends in U+FE0F, is one. The invisible characters that join letters or
emoji belong to a name only behind a visible character outside ASCII, so `HALT`
with a joiner behind it is an error, not a label. Names compare character by
character: `é` typed as one character and `é` typed as `e` with U+0301 are
different names. Mnemonics, numbers and local labels stay ASCII.

A line that opens with a visible character that starts no name and is no ASCII
digit or `:` is a comment. It warns when that character is outside ASCII and an
operation or `INCLUDE` follows the first word, as in `→x SET $1,5`; a `%` in
front silences it. An invisible character is a control character other than
tab, line feed and carriage return, such as a form feed; the blank Braille
pattern U+2800; or a character outside ASCII that Unicode calls white space or
default ignorable, such as a no-break space. It is an error in front of a
statement, after a `;` or a lone label too. Behind a statement it is an error
when it hides code: `TRAP`, a blank, a no-break space and `0,Fputs,StdOut`
fails, and so does `SET $1,5`, a blank, a form feed and `; SET $2,6`. A line
that holds only a form feed is empty.

**Case.** Mnemonics and directives are upper case. `add` is an ordinary symbol.

An operation whose operand is optional, such as `TRAP`, `POP` or `GREG`, reads
the next word as that operand. `TRAP stop here` fails because `stop` is an
undefined symbol. Write `TRAP % stop here`.

**Blanks around commas.** checksmix accepts `TRAP 0, Time, 2`. MMIXAL ends the
expression field at the first blank.

## Assembler directives

| Directive | Syntax | Effect |
| --- | --- | --- |
| `LOC` | `LOC expr` | Set the location counter to *expr* |
| `GREG` | `[label] GREG expr` / `[label] GREG` | Allocate a global register that starts at *expr*, or at 0; the label names the register |
| `IS` | `Name IS expr` | Define a name for a number or a register |
| `PREFIX` | `PREFIX str` | Put *str* in front of later names, except those that begin with `:` |
| `BYTE` | `BYTE expr,...` | Emit one byte for each value, and the UTF-8 bytes of each string |
| `WYDE` | `WYDE expr,...` | Emit one 16-bit wyde for each value, and one for each character in a string |
| `TETRA` | `TETRA expr,...` | Emit one 32-bit tetra for each value, and one for each character in a string |
| `OCTA` | `OCTA expr,...` | Emit one 64-bit octa for each value, and one for each character in a string |
| `LOCAL` | `LOCAL expr` | Fail assembly if register *expr* turns out to be global |
| `BSPEC` | `BSPEC expr` | Open special mode |
| `ESPEC` | `ESPEC` | Close special mode |
| `INCLUDE` | `INCLUDE file` | Assemble the named file at this point (see [INCLUDE](#include)) |

`GREG` allocates downward from `$254` to `$32`, so a program has at most 223.
`LOCAL`, `BSPEC` and `ESPEC` take no label.

**Strings.** A string in a `BYTE` list emits its UTF-8 bytes, so `BYTE "😀"`
emits `F0 9F 98 80`. In `WYDE`, `TETRA` and `OCTA` it emits one unit per
character, the character's Unicode scalar value. `BYTE "Hi",0` is three bytes
and `WYDE "Hi"` is two wydes. A lone `""` emits one zero unit with a warning.
An empty string inside a larger expression is an error.

Strings are not packed: `TETRA "abcd"` is four tetras, the same as
`TETRA 'a','b','c','d'`. Use `BYTE` for packed text.

An operator before a string applies to its first unit, and one after it to its
last: a byte in a `BYTE` list and a character elsewhere. `BYTE 1+"ace"+2,0`
emits `b`, `c`, `g` and 0, and `BYTE "😀"+1` emits `F0 9F 98 81`. In parentheses
a string must be one character long and stands for that character's value, so
`BYTE ("😀")` equals `BYTE '😀'` and warns that 128512 does not fit in a byte.
Only data directives accept strings. A string ends on the line where it starts.

**Alignment.** The assembler rounds the location counter up to a multiple of 4
before an instruction or a `TETRA`, 2 before a `WYDE` and 8 before an `OCTA`. A
label on the same line gets the rounded address. The skipped bytes load as zero.
`BYTE` is never aligned. A list is aligned once, before its first unit.

A label on a line of its own gets the counter before rounding:

```
        BYTE    1
Bare
Data    OCTA    2
```

`Bare` is 1 and `Data` is 8. A load through `Bare` rounds down to address 0 and
misses the octabyte, so put the label on the `OCTA` line.

**`LOC`.** `LOC` sets the counter exactly, without rounding. A label on a `LOC`
line gets the counter's old value: `X LOC @+500` names the first of the 500
bytes that `LOC` skips.

**End of memory.** An item may fill the last bytes up to `#FFFFFFFFFFFFFFFF`.
After that, an instruction, a data item, a label or `@` is an error until a
`LOC` moves the counter.

**Special mode.** `BSPEC expr` and `ESPEC` enclose data for other tools, and
MMIX loaders skip it. *expr* is the record type, from 0 to 65535. Between the
two, only `IS`, `PREFIX`, `GREG`, `LOCAL` and the four data directives are
legal, and `BSPEC` does not nest. The first four work as usual. The data goes to
the object file as one `lop_spec` record at the current location, and the
location counter does not move.

Values in the record are big-endian. A `WYDE` starts at the next multiple of 2,
and a `TETRA` or `OCTA` at the next multiple of 4. Gaps are zero, and so is the
end of the record's last tetra.

### Expressions

An expression combines constants, symbols, `@` and operators. Binary operators
have two precedence levels, and both group from the left. `2+3*4` is 14, and
`10-3-2` is 5. Parentheses override this: `(2+3)*4` is 20.

| Level | Operators |
| --- | --- |
| Strong (binds tighter) | `*` `/` `//` `%` `<<` `>>` `&` |
| Weak | `+` `-` `\|` `^` |

Arithmetic is unsigned and 64 bits wide:

| Operation | Value |
| --- | --- |
| `x+y`, `x-y`, `x*y` | the result mod 2⁶⁴ |
| `x/y` | ⌊x/y⌋; an error if `y` is 0 |
| `x%y` | the remainder of `x/y`; an error if `y` is 0 |
| `x//y` | ⌊2⁶⁴·x/y⌋; an error unless `x < y` |
| `x<<y`, `x>>y` | shift left or right, filling with zeros; 0 if `y` is 64 or more |
| `x&y`, `x\|y`, `x^y` | bitwise and, or, exclusive or |
| `+x`, `-x`, `~x` | `x`, its negative mod 2⁶⁴, its complement |
| `$x` | register number `x` |
| `&x` | always an error; MMIXAL gives the symbol's serial number |

A constant of 2⁶⁴ or more is also reduced mod 2⁶⁴:
`OCTA 18446744073709551621` assembles 5. Each instruction field then limits the
value it accepts (see [Operand ranges](#operand-ranges)).

**Blanks.** An expression may hold blanks around an operator, on both sides:
`SET $1,2 + 3` sets 5. Any other blank ends it, so `SETI $1,- 5` is an error;
write `SETI $1,-5`. Inside parentheses checksmix allows blanks anywhere, which
MMIXAL does not. [Line structure](#line-structure) says where the comment
starts.

**`%` and `//` after a blank.** Inside an expression `%` is the remainder
operator and `//` the fraction operator. After a blank they open a comment:

| Statement | `$1` |
| --- | --- |
| `SET $1,5%3` | 2 |
| `SET $1,(5 % 3)` | 2 |
| `SET $1,5 % 3` | 5, with `% 3` a comment |
| `SET $1,5 // 3` | 5, with `// 3` a comment |
| `SET $1,(2 + 3) % sum` | 5, with `% sum` a comment |

**Registers.** A value is either pure (a number or an address) or a register
(`$n`, a `GREG` label or a name set with `IS $n`). Adding a pure value to a
register, or subtracting one from it, gives a register. Subtracting two
registers gives a pure value. No other operator works on a register except
unary `+`.

```
x       IS      $1
y       IS      $10
        SET     $2,x+3      % x+3 is $4
        SET     $2,y-x      % y-x is the number 9
```

A register number may pass 255 inside an expression, but the final value must
be from 0 to 255.

**Redefinition.** A symbol may be defined again only with the same value. A
program may give a predefined symbol, such as `Halt`, a new value if nothing
earlier in the source has used it.

**`@`.** `@` is the current location, after any alignment. In a data list it is
the address of the first unit for every item.

**Forward references.** An operand may use a symbol defined later, inside a
larger expression too: `JMP Later+4` and `OCTA Later-8` assemble. MMIXAL does
not allow an operator on a forward reference. The operands of `LOC`, `IS`,
`GREG`, `LOCAL` and `BSPEC` may use only symbols already defined.

### Local symbols

A digit followed by `H` in the label field defines a local label. In an operand,
the digit followed by `B` means the nearest such label before this statement,
and `F` the nearest one after it. The letters are upper case.

```
2H      JMP     2F      % forward: to the second 2H below
        JMP     TestFail
2H      JMP     2B      % backward: to the first 2H above
```

Each digit is separate, and each may be defined any number of times. "Before"
and "after" follow source order, even where `LOC` moves to a lower address. A
statement's own label counts as neither, so `9H IS 9B+1` adds 1 to the previous
`9H`.

With no earlier label `2B` is 0. With no later label `2F` is an error.

### INCLUDE

`INCLUDE` is a checksmix extension. It assembles another file at that point:

```
INCLUDE lib.mms      % assembles lib.mms here
```

The path is relative to the directory of the file that contains the `INCLUDE`,
and may be in double quotes. Included files may include others. A file that
includes itself, directly or through another, is an error, and so is a file that
cannot be read. Errors inside an included file name that file and its own line
numbers. `INCLUDE`s nest at most 200 files deep.

`INCLUDE` needs a line of its own, without a label. A quoted file name ends at
its closing quote and an unquoted one at the first blank or `%`, so quote a path
that holds a blank. The rest of the line is a comment, but a `;` after the name
fails as a file that cannot be read.

### Line directives

A line directive says where the next line came from. Errors, warnings and
`mmixdb` then name that file and line:

```
# 13 "foo.mms"
        ADD     $1,$2,$3    % line 13 of foo.mms
        SET     $4,5        % line 14 of foo.mms
```

`# 13:5 "foo.mms"` also gives the column where the next line starts, for that
line alone. Without it the column is 1. The first form is MMIXAL's, and the
column is a checksmix extension.

The `#` must be in column 1. Any other line that starts with `#` is a comment.

`checksmix preprocess` prints a program with every `INCLUDE` expanded and
comment lines removed, save those that warn or fail, using line directives to
keep each position:

```
checksmix preprocess main.mms lib.mms -o combined.mms
```

### Global symbols and PREFIX

`PREFIX str` puts *str* in front of every later name that does not begin with
`:`, in labels and operands alike. `PREFIX :` turns this off. A name that begins
with `:` is taken as written, and `:x` and `x` are the same symbol when no
prefix is active.

Predefined symbols have no prefix, so write `:Halt` while a prefix is active:

```
        PREFIX  P_
Foo     TRAP    0,:Halt,0   % defines P_Foo
:Bar    TRAP    0,:Halt,0   % defines Bar
        PREFIX  Lib:
Sub     TRAP    0,:Halt,0   % defines Lib:Sub
        PREFIX  :
        SET     $1,Lib:Sub  % names Lib:Sub directly
```

Each `PREFIX` replaces the one before it. In MMIXAL a new prefix is itself
prefixed by the old one unless it begins with `:`.

A name may contain colons but not end with one. checksmix accepts a colon after
a label, as in `Main: SET $1,1`, if a blank follows it. `Main:SET` is a single
name.

### Multi-source assembly

`checksmix` and `mmixasm` accept several `.mms` files. They assemble the files
in command-line order as if they were one file, with one set of symbols.

```
checksmix run   main.mms lib.mms
checksmix check main.mms lib.mms
checksmix build -o prog.mmo main.mms lib.mms
mmixasm         main.mms lib.mms -o prog.mmo
```

### The `.mmo` object format

`checksmix build` writes MMIXAL's object format: a preamble, the assembled data
with its addresses and a postamble that holds the `GREG` values and the entry
point. The timestamp in the preamble is always zero, so the same source always
builds the same bytes.

`checksmix run` accepts only files in the form `build` writes. It rejects any
other record or format version. Rebuild a `.mmo` made by checksmix 0.3.12 or
earlier.

## Floating-point arithmetic

Floating-point instructions use IEEE 754 double precision. The predefined symbol
`Inf` is positive infinity.

Bits 17–16 of special register `rA` select the **rounding mode**:

| rA bits 17–16 | Mode | Meaning |
| --- | --- | --- |
| `0` | `ROUND_NEAR` | Round to nearest, ties to even (default) |
| `1` | `ROUND_OFF` | Round toward zero (truncate) |
| `2` | `ROUND_UP` | Round toward +∞ |
| `3` | `ROUND_DOWN` | Round toward −∞ |

Set the mode from a register, because the immediate form `PUT rA,Z` holds only
eight bits:

```
        SETML   $1,1        % mode 1, ROUND_OFF, in bits 17-16
        PUT     rA,$1
```

This also clears the flags and enable bits in the rest of `rA`. A value above
`#3FFFF` halts.

These instructions use the mode in `rA`: `FADD`, `FSUB`, `FMUL`, `FDIV`,
`FSQRT`, `FINT`, `FIX`, `FIXU`, `FLOT`, `FLOTI`, `FLOTU`, `FLOTUI`, `SFLOT`,
`SFLOTI`, `SFLOTU`, `SFLOTUI`, `STSF`, `STSFI`.

`FSQRT`, `FINT`, `FIX`, `FIXU` and the `FLOT` and `SFLOT` families also take an
optional `Y` operand that sets the mode for that one instruction, as in `FIX
$1,ROUND_UP,$2`. `Y` has its own numbering, and the predefined `ROUND_` symbols
hold these `Y` values:

| `Y` | Symbol | rA-equivalent mode |
| --- | --- | --- |
| `0` | `ROUND_CURRENT` | rA's current mode |
| `1` | `ROUND_OFF` | `1` |
| `2` | `ROUND_UP` | `2` |
| `3` | `ROUND_DOWN` | `3` |
| `4` | `ROUND_NEAR` | `0` |

Leaving `Y` out is the same as `0`. A `Y` above 4 halts.

**NaN operands.** These rules cover `FADD`, `FSUB`, `FMUL`, `FDIV`, `FREM`,
`FSQRT` and `FINT`. The result is `$Z` if `$Z` is a NaN, otherwise `$Y`. It is
always a quiet NaN, with the top bit of its fraction set. A signaling NaN
operand raises I. `FSUB` does not change the sign of a NaN `$Z`.

`FIX` and `FIXU` copy an infinite or NaN operand unchanged and raise I.

**Invalid operations.** Each of these raises I and gives the NaN
`#7FF8000000000000` with the sign shown:

| Operation | Sign of the result |
| --- | --- |
| `FADD`, ∞ + (−∞) | the sign of `$Z` |
| `FSUB`, ∞ − ∞ | the opposite of the sign of `$Z` |
| `FMUL`, 0 × ∞ | the product of the operands' signs |
| `FDIV`, 0/0 or ∞/∞ | the product of the operands' signs |
| `FREM`, infinite `$Y` or zero `$Z` | the sign of `$Y` |
| `FSQRT` of a negative number or −∞ | negative |

**Signed zero.** An `FADD` or `FSUB` result that is exactly zero is `+0`, except
that `(−0) + (−0)` is `−0`. In `ROUND_DOWN` it is `−0`, except that
`(+0) + (+0)` is `+0`.

### rA event flags

An exception sets its event flag in `rA`, unless it trips to a handler (see
[User trips](#user-trips)). Flags stay set until the program clears them. Read
them with `GET $X,rA` and write them with `PUT rA,$X`. The predefined symbols
`D_BIT` to `X_BIT` hold the bit values.

| Flag | rA bit | Kind | Raised when |
| --- | --- | --- | --- |
| X | `0x01` | floating | The result is inexact (rounded) |
| Z | `0x02` | floating | `FDIV` divides a finite nonzero number by zero; raised alone |
| U | `0x04` | floating | Underflow |
| O | `0x08` | floating | Overflow; always with X |
| I | `0x10` | floating | An invalid operation, a signaling NaN operand of an arithmetic instruction or `STSF`, any NaN operand of `FCMP`, `FCMPE` or `FEQLE`, or `FIX`/`FIXU` of an infinite or NaN operand |
| W | `0x20` | floating | `FIX`'s rounded result is below `−2^63` or above `2^63 − 1`; `FIXU` never raises it |
| V | `0x40` | integer | Integer overflow in `ADD`, `SUB`, `MUL`, `NEG`, `SL`, `STB`, `STW` or `STT`, or in `DIV` of `#8000000000000000` by −1 |
| D | `0x80` | integer | `DIV` by zero |

**Overflow.** The result depends on the rounding mode. "Max" is the largest
finite number of the format, which is a short float for `STSF`:

| Mode | Positive overflow | Negative overflow |
| --- | --- | --- |
| `ROUND_NEAR` | +∞ | −∞ |
| `ROUND_OFF` | +max | −max |
| `ROUND_UP` | +∞ | −max |
| `ROUND_DOWN` | +max | −∞ |

To decide whether O is raised, MMIX rounds the exact result in the current mode
as if the exponent had no limit. O is raised if that value is beyond max. A
result slightly above max in `ROUND_OFF` rounds back to max and raises only X.

**Underflow.** A result is tiny when, rounded to 53 bits (24 for `STSF`) in the
current mode with no lower limit on the exponent, it is nonzero and smaller in
magnitude than the smallest normal number, 2^−1022 (2^−126). A tiny result that
cannot be stored exactly raises U and X, even when it is stored as the smallest
normal number. One stored exactly, a remainder from `FREM` included, raises U
only if U is enabled. An exact zero never raises U, and `FSQRT` never gives a
subnormal result.

**No exception.** A subnormal operand raises nothing by itself, and neither does
±∞ divided by ±0, which is an exact infinity. `DIVU` never raises D. If `$Z` is
not greater than `rD`, including when it is zero, `DIVU` sets `$X` to `rD` and
`rR` to `$Y`.

### User trips

An exception can trip to a handler in the program. Each of the eight event flags
in `rA`'s low byte has an enable bit eight places to its left. Both bytes are in
the order `D V W I O U Z X`. Set an enable bit from a register, because an
immediate `PUT` reaches only the low byte. This program enables V, and its
handler returns at once:

```
        LOC     V_Handler
        GET     $255,rB     % restore $255
        RESUME  0
        LOC     #100
Main    SETL    $1,V_BIT<<8
        PUT     rA,$1
        NEG     $2,1
        SRU     $2,$2,1     % largest signed number
        ADD     $3,$2,1     % overflows and trips
        TRAP    0,Halt,0
```

The handlers for `D V W I O U Z X` are at `#10`, `#20`, `#30`, `#40`, `#50`,
`#60`, `#70` and `#80`, named `D_Handler` to `X_Handler`. `TRIP X,Y,Z` always
trips, to address `#00`.

If an instruction raises several exceptions, the first enabled one in that order
trips and its event flag is left alone. The others set their event flags,
enabled or not.

A trip sets these registers and then jumps to the handler:

| Register | Value |
| --- | --- |
| `rB` | the old `$255` |
| `$255` | `rJ` |
| `rW` | the address of the next instruction |
| `rX` | `#80000000` in the high tetra, the tripping instruction in the low tetra |
| `rY`, `rZ` | the instruction's operands |

An immediate operand appears in `rY` or `rZ` as its own value: `ADD $3,$2,5`
gives `rZ` = 5. So does a rounding mode, or the `Y` of `NEG`. A register operand
appears as its value before the instruction ran, even if the instruction then
overwrote that register. For `STB`, `STW`, `STT` and `STSF`, `rY` is the address
and `rZ` is the whole aligned octabyte in memory after the store.

`RESUME 0` returns from a handler. While `rX` is negative, as it is after every
trip, execution continues at `rW`. If the top byte of `rX` is 0, `RESUME`
instead runs the instruction in the low tetra of `rX` as if it were at `rW−4`,
then continues at `rW`. These forms halt:

- a top byte from 1 to 127 in `rX`
- a `RESUME` in the low tetra of `rX`
- `RESUME` with a nonzero operand

A trip to a handler address where the program assembled nothing halts, after it
sets the registers above. The diagnostic names the exception and the address.

### Epsilon instructions (FCMPE / FUNE / FEQLE)

These are the versions of `FCMP`, `FUN` and `FEQL` that treat close numbers as
equal. Special register `rE` holds the tolerance ε. Each number `u` has a
neighborhood of numbers close to it:

| `u` | Neighborhood of `u` |
| --- | --- |
| normal, with biased exponent field `e` | numbers within `2^(e−1022)·ε` of `u` |
| subnormal | numbers within `2^−1021·ε` of `u` |
| zero | zero only |
| `+∞`, ε < 1 | `+∞` only |
| `+∞`, 1 ≤ ε < 2 | everything except `−∞` |
| `+∞`, ε ≥ 2 | everything |

`−∞` mirrors `+∞`.

- `FCMPE` gives 0 if either operand is in the other's neighborhood. Otherwise it
  gives −1 if `$Y < $Z` and 1 if `$Y > $Z`.
- `FEQLE` gives 1 if each operand is in the other's neighborhood, otherwise 0.
- `FUNE` gives 1 if `$Y`, `$Z` or `rE` is a NaN or `rE` is negative, otherwise 0.
  It raises no exception.

In the cases where `FUNE` gives 1, `FCMPE` and `FEQLE` give 0 and raise I.

## TRAP interface

`TRAP 0,Code,Handle` makes a system call. *Code* is a predefined symbol from the
table, and *Handle* is a file handle from 0 to 255. A call with one more
argument takes it in `$255`. A call with two takes an address in `$255`, with
the first argument in the octa there and the second in the next octa. The result
replaces `$255`, and a negative result means failure.

| Code | Value | Extra arguments | Result in `$255` |
| --- | --- | --- | --- |
| `Halt` | 0 | `$255` = exit code | none; the program ends |
| `Fopen` | 1 | name address, mode | 0, or −1 |
| `Fclose` | 2 | — | 0, or −1 |
| `Fread` | 3 | buffer, size | 0 if all `size` bytes were read; `n − size` if the read stopped after `n` bytes; `−1 − size` on an error before the first byte |
| `Fgets` | 4 | buffer, size | characters stored, or −1 |
| `Fgetws` | 5 | buffer, size | wydes stored, or −1 |
| `Fwrite` | 6 | buffer, size | 0, or `n − size` after writing `n` |
| `Fputs` | 7 | `$255` = string address | bytes written, or −1 |
| `Fputws` | 8 | `$255` = string address | wydes written, or −1 |
| `Fseek` | 9 | `$255` = offset | 0, or −1 |
| `Ftell` | 10 | — | position, or −1 |

**`Fopen`.** The program chooses the handle. If it is already open, `Fopen`
closes it first, and a failed open leaves it closed. The mode decides what the
handle can do:

| Mode | Value | Read | Write | Seek | Truncates the file |
| --- | --- | --- | --- | --- | --- |
| `TextRead` | 0 | yes | no | no | no |
| `TextWrite` | 1 | no | yes | no | yes |
| `BinaryRead` | 2 | yes | no | yes | no |
| `BinaryWrite` | 3 | no | yes | yes | yes |
| `BinaryReadWrite` | 4 | yes | yes | yes | yes |

After a read on a `BinaryReadWrite` handle, writes fail until an `Fseek`. After
a write, reads fail until an `Fseek`. A call that the handle does not allow
returns the failure value from the table and touches no file. `Fread` returns
`−1 − size` then, and `Fwrite` returns `−size`.

The file name ends at the first zero byte. checksmix passes it to the host
unchanged, except that a name that is not valid UTF-8 returns −1. The reference
accepts any name the host allows.

**`Fread` and `Fwrite`.** `size` is a full 64-bit number with no upper limit. A
size of 0 moves nothing. An `Fread` of a huge size from an endless device such
as `/dev/zero` keeps going, and `--max-steps` cannot stop it, because the whole
`TRAP` counts as one instruction.

**`Fgets` and `Fgetws`.** `Fgets` reads up to `size − 1` characters, stopping
after a newline or at end of file, and stores a zero byte after them. It returns
−1 if `size` is 0 or nothing was read. `Fgetws` does the same with wydes. It
stops after the wyde `#000A` and rounds the buffer address down to even.

**`Fputs` and `Fputws`.** They write up to, but not including, the first zero
byte or zero wyde. A write error returns −1, even if part of the string was
written. Wydes go to and from files as two bytes in memory order.

**`Fseek`.** An offset of 0 or more counts from the start of the file. A
negative offset counts from the end: −1 is the end itself and −2 is the last
byte.

**Standard streams.** Handles 0, 1 and 2 (`StdIn`, `StdOut`, `StdErr`) are open
at the start, the first for reading and the others for writing. In checksmix
`Fopen` and `Fclose` on them return −1 and change nothing. The reference lets a
program reopen them.

`checksmix run` reads `StdIn` from the shell. In `mmixdb`, `StdIn` reads the
file given by `--stdin FILE`, from its start on every run. Without that option a
read fails.

### Extensions

checksmix adds two calls:

| Code | Value | Behavior |
| --- | --- | --- |
| `Fputc` | `#80` | Write the low byte of `$255` to `Handle`. Returns 0, or −1. The handle rules are the same as for `Fputs`. |
| `Time` | `#81` | Return the time since the Unix epoch. `Handle` selects the unit: 0 seconds, 1 milliseconds, 2 microseconds. Any other unit returns 0. |

Any other `TRAP` halts with the PC on the `TRAP`. First it sets the registers
that the reference defines for a kernel: `rBB` to `$255`, `$255` to `rJ`, `rWW`
to the address of the next instruction, `rXX` to `#80000000` and the `TRAP`
instruction, and `rYY` and `rZZ` to `$Y` and `$Z`.

## Register stack

Registers below `rL` are local, those from `rG` up are global, and those between
are marginal. A marginal register reads as zero.

**`rL`.** Writing a marginal register `$X` makes it local: `rL` becomes X+1, and
the registers in between become local with value zero. `rL` rises before the
instruction runs, so `GET $X,rL` stores the raised value. `PUT rL,z` can only
lower `rL`, and the registers it drops become zero.

**`rG`.** `PUT rG,z` needs `z` from 32 to 255 and at least `rL`; any other value
halts. Every register between the old and new `rG` becomes zero.

**`PUSHJ`.** The register stack is in memory at the address in `rO`.
`PUSHJ $X,addr` saves the caller's registers there and renumbers the rest. If X
is below `rG`:

1. `$0` to `$(X-1)` go to memory at `rO`, followed by an octa that holds X. That
   last slot is called the hole.
2. `rO` rises by 8(X+1).
3. `$(X+1)` becomes the callee's `$0`, `$(X+2)` its `$1` and so on. `rL` drops by
   X+1, but not below 0.
4. `rJ` gets the return address.

If X is `rG` or more, all the local registers are saved, the hole holds `rL` and
the callee starts with `rL` = 0. `PUSHGO` differs only in how it computes the
address.

**`POP`.** `POP X,YZ` returns X values from the callee and jumps to `rJ + 4·YZ`.
Let x be the number in the hole, which is the X of the `PUSHJ` when that was
below `rG`:

1. The caller's `$0` to `$(x-1)` come back from memory.
2. `$x` gets the callee's last value, `$(X-1)`, or zero if X is 0.
3. `$(x+1)` and up get the callee's `$0` to `$(X-2)`.
4. `rO` returns to its value before the `PUSHJ`, and `rL` becomes x+X or `rG`,
   whichever is smaller.

If X is more than the callee's `rL`, X becomes `rL`+1 and `$x` gets zero. With
no frame on the stack, `POP` only jumps.

`POP` leaves `rJ` unchanged. A subroutine that calls another must save `rJ`
first with `GET $k,rJ`, and restore it with `PUT rJ,$k` before its own `POP`.

**`SAVE`.** `SAVE $X,0` pushes the whole context onto the register stack. `$X`
must be global. The context is stored upward from `rO` in this order:

1. the local registers, then an octa that holds `rL`
2. the global registers, `$rG` to `$255`
3. `rB rD rE rH rJ rM rR rP rW rX rY rZ`
4. one octa with `rG` in its top byte and `rA` in its low bits

`$X` gets the address of that last octa. `rO` becomes the address after it, and
`rL` becomes 0.

**`UNSAVE`.** `UNSAVE $Z`, also written `UNSAVE 0,$Z`, restores the context
whose last octa is at the address in `$Z`. `rO` returns to its value before the
`SAVE`. If the saved `rG` is outside 32 to 255, the saved `rA` is above `#3FFFF`
or the saved `rL` is above the saved `rG`, `UNSAVE` halts and changes nothing.

**Zero fields.** These fields must be zero, or the instruction halts: Y and Z of
`SAVE`, X and Y of `UNSAVE` and `RESUME`, and Y of `GET` and `PUT`.

**`rS`.** `rS` always equals `rO`. In MMIXware `rS` can lag behind `rO`.

Measured on MMIXware, with the same results in checksmix:

| Program | Register | MMIXware |
|---|---|---|
| Caller sets `$1..$5` = 111..555; `PUSHJ $0`; callee sets `$0`=999, `$1`=777; `POP 1,0` | `$0` | 999 |
| | `$1..$5` | 0 |
| | `rL` | 1 |
| Caller sets `$0..$6` = 10..70; `PUSHJ $3`; callee sets `$0,$1,$2` = 801,802,803; `POP 2,0` | `$0..$2` | 10, 20, 30 |
| | `$3` (hole) | 802 |
| | `$4` | 801 |
| | `$5, $6` | 0, 0 |
| | `rL` | 5 |

## Operand counts

Most mnemonics take a fixed number of operands. These also take fewer:

| Form | Fields |
| --- | --- |
| `TRAP x,y,z` / `TRIP` / `SWYM` | X, Y, Z |
| `TRAP x,yz` / `TRIP` / `SWYM` | X=x, Y=yz>>8, Z=yz&255 |
| `TRAP xyz` / `TRIP` / `SWYM` | X=xyz>>16, Y=(xyz>>8)&255, Z=xyz&255 |
| bare `TRAP` / `TRIP` / `SWYM` | every field 0 |
| `POP p,yz` | X=p, YZ=yz |
| `POP xyz` | XYZ=xyz |
| bare `POP` | every field 0 |
| bare `RESUME` / `SYNC` | XYZ=0 |
| `UNSAVE $Z` | the same as `UNSAVE 0,$Z` |
| bare `UNSAVE` / bare `SAVE` | error |
| `NEG $X,z` / `NEGU $X,z` | the same as `NEG $X,0,z` |
| `label GREG` with no operand | a global register holding 0 |
| `PUSHJ`, `PUSHJB`, `PUSHGO` X | a byte or a register |
| `PRELD`, `PREGO`, `PREST`, `SYNCD`, `SYNCID`, `STCO` X | a byte or a register |

Where a field takes a byte or a register, a register stands for its number. Its
contents are not read, so `PUSHJ 3,addr` and `PUSHJ $3,addr` assemble the same
tetra. `x`, `y` and `z` of the three-operand `TRAP`, `TRIP` and `SWYM`, and `x`
of the two-operand form, work this way too. `yz`, `xyz` and the operands of
`POP` must be pure values.

A list that ends in a comma, such as `TRAP 0,`, is an error.

## Operand ranges

A value that does not fit its instruction field is an error:

| Field | Range | Sites |
| --- | --- | --- |
| Special register | `0..31` | `GET`'s `Z`; `PUT`'s and `PUTI`'s `X` |
| Byte | `0..255` | every immediate `Z`; `X`, `Y` and `Z` of `TRAP`/`TRIP`/`SWYM`; `Y` of `NEG`/`NEGU` and of the float rounding-mode forms; `SAVE`'s `Z`; `UNSAVE`'s `X`; `X` of `POP p,yz`; the byte `X` of `PUSHJ`, `PUSHGO`, `STCO` and the cache instructions |
| Wyde | `0..65535` | `SET` with an immediate and the sixteen wyde immediates `SETL`, `SETH`, `SETMH`, `SETML`, `INCL`, `INCH`, `INCMH`, `INCML`, `ORH`, `ORMH`, `ORML`, `ORL`, `ANDNH`, `ANDNMH`, `ANDNML`, `ANDNL`; `yz` of `TRAP`/`TRIP`/`SWYM` and `POP` |
| Three bytes | `0..16777215` | `xyz` of `TRAP`/`TRIP`/`SWYM` and `POP`; `RESUME`; `SYNC` |

A negative value never fits. `ADD $1,$2,-1` and `SET $1,-1` are errors; use
`SUB`, `SETI` or `NEG`. MMIXAL only warns and keeps the low bits.

Data directives do as MMIXAL does. `BYTE`, `WYDE` and `TETRA` warn about a value
that is too wide and keep its low bits, so `BYTE 256` emits 0. Every value fits
an `OCTA`.

## Instruction table

The Mnemonic column lists each opcode by its internal name. Write what the
Operands column shows. `$Z` there is a register and `Z` a number, and the
assembler picks the opcode from the operand you give: `ADD $1,$2,3` assembles
`ADDI`. It also accepts the immediate spelling, `ADDI $1,$2,3`.

`addr` after a load, store, `GO`, `PUSHGO`, `LDA` or cache instruction is a
register or an address within reach of a `GREG` base (see
[Memory access](#memory-access)). After a branch, `JMP`, `PUSHJ` or `GETA` it is
a code address, whose limits are given below the table.

| Mnemonic | Operands | Description |
| --- | --- | --- |
| `SET` | `SET $X, $Y` / `SET $X, imm` | Copy a register, or load a constant from 0 to `#FFFF`; assembles as `ORI $X, $Y, 0` or `SETL $X, imm` |
| `SETI` | `SETI $X, imm` | checksmix extension: set a full 64-bit constant, in four tetras |
| `SETL` | `SETL $X, YZ` | Set low wyde; the other 48 bits become zero |
| `SETH` | `SETH $X, YZ` | Set high wyde; the other 48 bits become zero |
| `SETMH` | `SETMH $X, YZ` | Set medium-high wyde; the other 48 bits become zero |
| `SETML` | `SETML $X, YZ` | Set medium-low wyde; the other 48 bits become zero |
| `INCH` | `INCH $X, YZ` | Add into the high wyde; the other 48 bits are preserved |
| `INCMH` | `INCMH $X, YZ` | Add into the medium-high wyde; a carry propagates into the high wyde |
| `INCML` | `INCML $X, YZ` | Add into the medium-low wyde; a carry propagates into the higher wydes |
| `INCL` | `INCL $X, YZ` | Add into the low wyde, unsigned wrapping; a carry propagates into the higher wydes |
| `ORH` | `ORH $X, YZ` | Set bits in the high wyde; the other 48 bits are preserved |
| `ORMH` | `ORMH $X, YZ` | Set bits in the medium-high wyde; the other 48 bits are preserved |
| `ORML` | `ORML $X, YZ` | Set bits in the medium-low wyde; the other 48 bits are preserved |
| `ORL` | `ORL $X, YZ` | Set bits in the low wyde; the other 48 bits are preserved |
| `ANDNH` | `ANDNH $X, YZ` | Clear bits in the high wyde; the other 48 bits are preserved |
| `ANDNMH` | `ANDNMH $X, YZ` | Clear bits in the medium-high wyde; the other 48 bits are preserved |
| `ANDNML` | `ANDNML $X, YZ` | Clear bits in the medium-low wyde; the other 48 bits are preserved |
| `ANDNL` | `ANDNL $X, YZ` | Clear bits in the low wyde; the other 48 bits are preserved |
| `LDB` | `LDB $X, $Y, $Z` / `LDB $X, addr` | Load byte signed |
| `LDBI` | `LDB $X, $Y, Z` | Load byte signed (immediate) |
| `LDBU` | `LDBU $X, $Y, $Z` / `LDBU $X, addr` | Load byte unsigned |
| `LDBUI` | `LDBU $X, $Y, Z` | Load byte unsigned (immediate) |
| `LDW` | `LDW $X, $Y, $Z` / `LDW $X, addr` | Load wyde signed |
| `LDWI` | `LDW $X, $Y, Z` | Load wyde signed (immediate) |
| `LDWU` | `LDWU $X, $Y, $Z` / `LDWU $X, addr` | Load wyde unsigned |
| `LDWUI` | `LDWU $X, $Y, Z` | Load wyde unsigned (immediate) |
| `LDT` | `LDT $X, $Y, $Z` / `LDT $X, addr` | Load tetra signed |
| `LDTI` | `LDT $X, $Y, Z` | Load tetra signed (immediate) |
| `LDTU` | `LDTU $X, $Y, $Z` / `LDTU $X, addr` | Load tetra unsigned |
| `LDTUI` | `LDTU $X, $Y, Z` | Load tetra unsigned (immediate) |
| `LDO` | `LDO $X, $Y, $Z` / `LDO $X, addr` | Load octa |
| `LDOI` | `LDO $X, $Y, Z` | Load octa (immediate) |
| `LDOU` | `LDOU $X, $Y, $Z` / `LDOU $X, addr` | Load octa unsigned |
| `LDOUI` | `LDOU $X, $Y, Z` | Load octa unsigned (immediate) |
| `LDUNC` | `LDUNC $X, $Y, $Z` / `LDUNC $X, addr` | Load octa uncached |
| `LDUNCI` | `LDUNC $X, $Y, Z` | Load octa uncached (immediate) |
| `LDHT` | `LDHT $X, $Y, $Z` / `LDHT $X, addr` | Load high tetra |
| `LDHTI` | `LDHT $X, $Y, Z` | Load high tetra (immediate) |
| `LDSF` | `LDSF $X, $Y, $Z` / `LDSF $X, addr` | Load short float (widen f32 → f64) |
| `LDSFI` | `LDSF $X, $Y, Z` | Load short float (immediate) |
| `LDVTS` | `LDVTS $X, $Y, $Z` / `LDVTS $X, addr` | Load virtual translation status; always 0 in checksmix |
| `LDVTSI` | `LDVTS $X, $Y, Z` | Load virtual translation status (immediate); always 0 in checksmix |
| `CSWAP` | `CSWAP $X, $Y, $Z` / `CSWAP $X, addr` | Compare and swap: if `M8[$Y+$Z] = rP`, store `$X` there and set `$X ← 1`; otherwise `rP ← M8[$Y+$Z]` and `$X ← 0` |
| `CSWAPI` | `CSWAP $X, $Y, Z` | Compare and swap (immediate), with `M8[$Y+Z]` |
| `LDA` | `LDA $X, $Y, $Z` / `LDA $X, addr` | Load address of `$Y + $Z`; the same instruction as `ADDU` |
| `LDAI` | `LDA $X, $Y, Z` / `LDAI $X, addr` | Load address of `$Y + Z`; the same instruction as `ADDU` immediate |
| `STB` | `STB $X, $Y, $Z` / `STB $X, addr` | Store byte signed |
| `STBI` | `STB $X, $Y, Z` | Store byte signed (immediate) |
| `STBU` | `STBU $X, $Y, $Z` / `STBU $X, addr` | Store byte unsigned |
| `STBUI` | `STBU $X, $Y, Z` | Store byte unsigned (immediate) |
| `STW` | `STW $X, $Y, $Z` / `STW $X, addr` | Store wyde signed |
| `STWI` | `STW $X, $Y, Z` | Store wyde signed (immediate) |
| `STWU` | `STWU $X, $Y, $Z` / `STWU $X, addr` | Store wyde unsigned |
| `STWUI` | `STWU $X, $Y, Z` | Store wyde unsigned (immediate) |
| `STT` | `STT $X, $Y, $Z` / `STT $X, addr` | Store tetra signed |
| `STTI` | `STT $X, $Y, Z` | Store tetra signed (immediate) |
| `STTU` | `STTU $X, $Y, $Z` / `STTU $X, addr` | Store tetra unsigned |
| `STTUI` | `STTU $X, $Y, Z` | Store tetra unsigned (immediate) |
| `STO` | `STO $X, $Y, $Z` / `STO $X, addr` | Store octa |
| `STOI` | `STO $X, $Y, Z` | Store octa (immediate) |
| `STOU` | `STOU $X, $Y, $Z` / `STOU $X, addr` | Store octa unsigned |
| `STOUI` | `STOU $X, $Y, Z` | Store octa unsigned (immediate) |
| `STUNC` | `STUNC $X, $Y, $Z` / `STUNC $X, addr` | Store octa uncached |
| `STUNCI` | `STUNC $X, $Y, Z` | Store octa uncached (immediate) |
| `STCO` | `STCO X, $Y, $Z` / `STCO X, addr` | Store the byte `X` as an octabyte |
| `STCOI` | `STCO X, $Y, Z` | Store the byte `X` as an octabyte (immediate) |
| `STHT` | `STHT $X, $Y, $Z` / `STHT $X, addr` | Store high tetra |
| `STHTI` | `STHT $X, $Y, Z` | Store high tetra (immediate) |
| `STSF` | `STSF $X, $Y, $Z` / `STSF $X, addr` | Store short float (narrow f64 → f32, honors rA rounding) |
| `STSFI` | `STSF $X, $Y, Z` | Store short float (immediate) |
| `ADD` | `ADD $X, $Y, $Z` | Add signed (sets overflow) |
| `ADDI` | `ADD $X, $Y, Z` | Add signed immediate |
| `ADDU` | `ADDU $X, $Y, $Z` | Add unsigned (wrapping, same as LDA) |
| `ADDUI` | `ADDU $X, $Y, Z` | Add unsigned immediate |
| `ADDU2` | `2ADDU $X, $Y, $Z` | `$X = 2*$Y + $Z` unsigned |
| `ADDU2I` | `2ADDU $X, $Y, Z` | `$X = 2*$Y + Z` unsigned |
| `ADDU4` | `4ADDU $X, $Y, $Z` | `$X = 4*$Y + $Z` unsigned |
| `ADDU4I` | `4ADDU $X, $Y, Z` | `$X = 4*$Y + Z` unsigned |
| `ADDU8` | `8ADDU $X, $Y, $Z` | `$X = 8*$Y + $Z` unsigned |
| `ADDU8I` | `8ADDU $X, $Y, Z` | `$X = 8*$Y + Z` unsigned |
| `ADDU16` | `16ADDU $X, $Y, $Z` | `$X = 16*$Y + $Z` unsigned |
| `ADDU16I` | `16ADDU $X, $Y, Z` | `$X = 16*$Y + Z` unsigned |
| `SUB` | `SUB $X, $Y, $Z` | Subtract signed (sets overflow) |
| `SUBI` | `SUB $X, $Y, Z` | Subtract signed immediate |
| `SUBU` | `SUBU $X, $Y, $Z` | Subtract unsigned (wrapping) |
| `SUBUI` | `SUBU $X, $Y, Z` | Subtract unsigned immediate |
| `NEG` | `NEG $X, Y, $Z` / `NEG $X, $Z` | `$X = Y − $Z` signed (Y is a number; omitted Y is 0) |
| `NEGI` | `NEG $X, Y, Z` | `$X = Y − Z` signed |
| `NEGU` | `NEGU $X, Y, $Z` / `NEGU $X, $Z` | `$X = Y − $Z` unsigned (omitted Y is 0) |
| `NEGUI` | `NEGU $X, Y, Z` | `$X = Y − Z` unsigned |
| `MUL` | `MUL $X, $Y, $Z` | Multiply signed |
| `MULI` | `MUL $X, $Y, Z` | Multiply signed immediate |
| `MULU` | `MULU $X, $Y, $Z` | Multiply unsigned (high half in rH) |
| `MULUI` | `MULU $X, $Y, Z` | Multiply unsigned immediate |
| `DIV` | `DIV $X, $Y, $Z` | Divide signed (remainder in rR) |
| `DIVI` | `DIV $X, $Y, Z` | Divide signed immediate |
| `DIVU` | `DIVU $X, $Y, $Z` | Divide unsigned: `rD` and `$Y` together are the 128-bit dividend (remainder in rR) |
| `DIVUI` | `DIVU $X, $Y, Z` | Divide unsigned immediate |
| `FCMP` | `FCMP $X, $Y, $Z` | Floating compare: `$X` = −1/0/+1; unordered operands give 0 and raise I |
| `FUN` | `FUN $X, $Y, $Z` | Floating unordered: `$X` = 1 if either operand is a NaN, else 0 |
| `FEQL` | `FEQL $X, $Y, $Z` | Floating equal: `$X` = 1 if equal, else 0 |
| `FCMPE` | `FCMPE $X, $Y, $Z` | Floating compare with epsilon (rE) |
| `FUNE` | `FUNE $X, $Y, $Z` | Floating unordered with epsilon (rE) |
| `FEQLE` | `FEQLE $X, $Y, $Z` | Floating equivalent with epsilon (rE) |
| `FADD` | `FADD $X, $Y, $Z` | Floating add (honors rA rounding) |
| `FSUB` | `FSUB $X, $Y, $Z` | Floating subtract (honors rA rounding) |
| `FMUL` | `FMUL $X, $Y, $Z` | Floating multiply (honors rA rounding) |
| `FDIV` | `FDIV $X, $Y, $Z` | Floating divide (honors rA rounding) |
| `FREM` | `FREM $X, $Y, $Z` | Floating remainder (IEEE 754 round-half-to-even); a zero remainder takes the dividend's sign |
| `FSQRT` | `FSQRT $X, $Z` / `FSQRT $X, Y, $Z` | Floating square root (honors rA rounding; Y = mode override) |
| `FINT` | `FINT $X, $Z` / `FINT $X, Y, $Z` | Round float to integer (honors rA rounding; Y = mode override) |
| `FIX` | `FIX $X, $Z` / `FIX $X, Y, $Z` | Convert float → signed integer (honors rA rounding; Y = mode override) |
| `FIXU` | `FIXU $X, $Z` / `FIXU $X, Y, $Z` | Convert float → unsigned integer, reduced mod 2^64 (honors rA rounding; Y = mode override) |
| `FLOT` | `FLOT $X, $Z` / `FLOT $X, Y, $Z` | Convert signed integer → float (honors rA rounding; Y = mode override) |
| `FLOTI` | `FLOT $X, Z` / `FLOT $X, Y, Z` | Convert signed integer → float immediate (honors rA rounding; Y = mode override) |
| `FLOTU` | `FLOTU $X, $Z` / `FLOTU $X, Y, $Z` | Convert unsigned integer → float (honors rA rounding; Y = mode override) |
| `FLOTUI` | `FLOTU $X, Z` / `FLOTU $X, Y, Z` | Convert unsigned integer → float immediate (honors rA rounding; Y = mode override) |
| `SFLOT` | `SFLOT $X, $Z` / `SFLOT $X, Y, $Z` | Convert signed integer → short float (honors rA rounding; Y = mode override) |
| `SFLOTI` | `SFLOT $X, Z` / `SFLOT $X, Y, Z` | Convert signed integer → short float immediate (honors rA rounding; Y = mode override) |
| `SFLOTU` | `SFLOTU $X, $Z` / `SFLOTU $X, Y, $Z` | Convert unsigned integer → short float (honors rA rounding; Y = mode override) |
| `SFLOTUI` | `SFLOTU $X, Z` / `SFLOTU $X, Y, Z` | Convert unsigned integer → short float immediate (honors rA rounding; Y = mode override) |
| `CMP` | `CMP $X, $Y, $Z` | Compare signed: `$X` = −1/0/+1 |
| `CMPI` | `CMP $X, $Y, Z` | Compare signed immediate |
| `CMPU` | `CMPU $X, $Y, $Z` | Compare unsigned: `$X` = −1/0/+1 |
| `CMPUI` | `CMPU $X, $Y, Z` | Compare unsigned immediate |
| `AND` | `AND $X, $Y, $Z` | Bitwise AND |
| `ANDI` | `AND $X, $Y, Z` | Bitwise AND immediate |
| `OR` | `OR $X, $Y, $Z` | Bitwise OR |
| `ORI` | `OR $X, $Y, Z` | Bitwise OR immediate |
| `XOR` | `XOR $X, $Y, $Z` | Bitwise XOR |
| `XORI` | `XOR $X, $Y, Z` | Bitwise XOR immediate |
| `ANDN` | `ANDN $X, $Y, $Z` | Bitwise AND-NOT (`$Y & ~$Z`) |
| `ANDNI` | `ANDN $X, $Y, Z` | Bitwise AND-NOT immediate |
| `ORN` | `ORN $X, $Y, $Z` | Bitwise OR-NOT (`$Y \| ~$Z`) |
| `ORNI` | `ORN $X, $Y, Z` | Bitwise OR-NOT immediate |
| `NAND` | `NAND $X, $Y, $Z` | Bitwise NAND |
| `NANDI` | `NAND $X, $Y, Z` | Bitwise NAND immediate |
| `NOR` | `NOR $X, $Y, $Z` | Bitwise NOR |
| `NORI` | `NOR $X, $Y, Z` | Bitwise NOR immediate |
| `NXOR` | `NXOR $X, $Y, $Z` | Bitwise XNOR |
| `NXORI` | `NXOR $X, $Y, Z` | Bitwise XNOR immediate |
| `MUX` | `MUX $X, $Y, $Z` | Bitwise multiplex using rM mask |
| `MUXI` | `MUX $X, $Y, Z` | Bitwise multiplex immediate |
| `BDIF` | `BDIF $X, $Y, $Z` | Byte difference (saturating, each byte) |
| `BDIFI` | `BDIF $X, $Y, Z` | Byte difference immediate; Z is the octabyte `#00…0Z`, so only the low byte subtracts |
| `WDIF` | `WDIF $X, $Y, $Z` | Wyde difference (saturating) |
| `WDIFI` | `WDIF $X, $Y, Z` | Wyde difference immediate; Z is the octabyte `#00…0Z`, so only the low wyde subtracts |
| `TDIF` | `TDIF $X, $Y, $Z` | Tetra difference (saturating) |
| `TDIFI` | `TDIF $X, $Y, Z` | Tetra difference immediate; Z is the octabyte `#00…0Z`, so only the low tetra subtracts |
| `ODIF` | `ODIF $X, $Y, $Z` | Octa difference (saturating) |
| `ODIFI` | `ODIF $X, $Y, Z` | Octa difference immediate |
| `SADD` | `SADD $X, $Y, $Z` | Sideways add (population count of `$Y & ~$Z`) |
| `SADDI` | `SADD $X, $Y, Z` | Sideways add immediate |
| `MOR` | `MOR $X, $Y, $Z` | Matrix OR (boolean 8×8 matrix multiply) |
| `MORI` | `MOR $X, $Y, Z` | Matrix OR immediate |
| `MXOR` | `MXOR $X, $Y, $Z` | Matrix XOR |
| `MXORI` | `MXOR $X, $Y, Z` | Matrix XOR immediate |
| `SL` | `SL $X, $Y, $Z` | Shift left (signed, sets overflow) |
| `SLI` | `SL $X, $Y, Z` | Shift left immediate |
| `SLU` | `SLU $X, $Y, $Z` | Shift left unsigned |
| `SLUI` | `SLU $X, $Y, Z` | Shift left unsigned immediate |
| `SR` | `SR $X, $Y, $Z` | Shift right signed (arithmetic) |
| `SRI` | `SR $X, $Y, Z` | Shift right signed immediate |
| `SRU` | `SRU $X, $Y, $Z` | Shift right unsigned (logical) |
| `SRUI` | `SRU $X, $Y, Z` | Shift right unsigned immediate |
| `JMP` | `JMP addr` | Unconditional jump (24-bit relative offset) |
| `JMPB` | `JMPB addr` | Unconditional jump, backward target required |
| `BN` | `BN $X, addr` | Branch if `$X < 0` |
| `BNB` | `BNB $X, addr` | Branch if `$X < 0` (backward target required) |
| `BZ` | `BZ $X, addr` | Branch if `$X == 0` |
| `BZB` | `BZB $X, addr` | Branch if `$X == 0` (backward target required) |
| `BP` | `BP $X, addr` | Branch if `$X > 0` |
| `BPB` | `BPB $X, addr` | Branch if `$X > 0` (backward target required) |
| `BOD` | `BOD $X, addr` | Branch if `$X` is odd |
| `BODB` | `BODB $X, addr` | Branch if `$X` is odd (backward target required) |
| `BNN` | `BNN $X, addr` | Branch if `$X >= 0` |
| `BNNB` | `BNNB $X, addr` | Branch if `$X >= 0` (backward target required) |
| `BNZ` | `BNZ $X, addr` | Branch if `$X != 0` |
| `BNZB` | `BNZB $X, addr` | Branch if `$X != 0` (backward target required) |
| `BNP` | `BNP $X, addr` | Branch if `$X <= 0` |
| `BNPB` | `BNPB $X, addr` | Branch if `$X <= 0` (backward target required) |
| `BEV` | `BEV $X, addr` | Branch if `$X` is even |
| `BEVB` | `BEVB $X, addr` | Branch if `$X` is even (backward target required) |
| `PBN` | `PBN $X, addr` | Probable branch if negative |
| `PBNB` | `PBNB $X, addr` | Probable branch if negative (backward target required) |
| `PBZ` | `PBZ $X, addr` | Probable branch if zero |
| `PBZB` | `PBZB $X, addr` | Probable branch if zero (backward target required) |
| `PBP` | `PBP $X, addr` | Probable branch if positive |
| `PBPB` | `PBPB $X, addr` | Probable branch if positive (backward target required) |
| `PBOD` | `PBOD $X, addr` | Probable branch if odd |
| `PBODB` | `PBODB $X, addr` | Probable branch if odd (backward target required) |
| `PBNN` | `PBNN $X, addr` | Probable branch if non-negative |
| `PBNNB` | `PBNNB $X, addr` | Probable branch if non-negative (backward target required) |
| `PBNZ` | `PBNZ $X, addr` | Probable branch if non-zero |
| `PBNZB` | `PBNZB $X, addr` | Probable branch if non-zero (backward target required) |
| `PBNP` | `PBNP $X, addr` | Probable branch if non-positive |
| `PBNPB` | `PBNPB $X, addr` | Probable branch if non-positive (backward target required) |
| `PBEV` | `PBEV $X, addr` | Probable branch if even |
| `PBEVB` | `PBEVB $X, addr` | Probable branch if even (backward target required) |
| `CSN` | `CSN $X, $Y, $Z` | Conditional set if `$Y < 0` |
| `CSNI` | `CSNI $X, $Y, Z` | Conditional set if `$Y < 0` (immediate) |
| `CSZ` | `CSZ $X, $Y, $Z` | Conditional set if `$Y == 0` |
| `CSZI` | `CSZI $X, $Y, Z` | Conditional set if `$Y == 0` (immediate) |
| `CSP` | `CSP $X, $Y, $Z` | Conditional set if `$Y > 0` |
| `CSPI` | `CSPI $X, $Y, Z` | Conditional set if `$Y > 0` (immediate) |
| `CSOD` | `CSOD $X, $Y, $Z` | Conditional set if `$Y` is odd |
| `CSODI` | `CSODI $X, $Y, Z` | Conditional set if `$Y` is odd (immediate) |
| `CSNN` | `CSNN $X, $Y, $Z` | Conditional set if `$Y >= 0` |
| `CSNNI` | `CSNNI $X, $Y, Z` | Conditional set if `$Y >= 0` (immediate) |
| `CSNZ` | `CSNZ $X, $Y, $Z` | Conditional set if `$Y != 0` |
| `CSNZI` | `CSNZI $X, $Y, Z` | Conditional set if `$Y != 0` (immediate) |
| `CSNP` | `CSNP $X, $Y, $Z` | Conditional set if `$Y <= 0` |
| `CSNPI` | `CSNPI $X, $Y, Z` | Conditional set if `$Y <= 0` (immediate) |
| `CSEV` | `CSEV $X, $Y, $Z` | Conditional set if `$Y` is even |
| `CSEVI` | `CSEVI $X, $Y, Z` | Conditional set if `$Y` is even (immediate) |
| `ZSN` | `ZSN $X, $Y, $Z` | Zero or set `$Z` into `$X` if `$Y < 0` |
| `ZSNI` | `ZSNI $X, $Y, Z` | Zero or set immediate if `$Y < 0` |
| `ZSZ` | `ZSZ $X, $Y, $Z` | Zero or set if `$Y == 0` |
| `ZSZI` | `ZSZI $X, $Y, Z` | Zero or set immediate if `$Y == 0` |
| `ZSP` | `ZSP $X, $Y, $Z` | Zero or set if `$Y > 0` |
| `ZSPI` | `ZSPI $X, $Y, Z` | Zero or set immediate if `$Y > 0` |
| `ZSOD` | `ZSOD $X, $Y, $Z` | Zero or set if `$Y` is odd |
| `ZSODI` | `ZSODI $X, $Y, Z` | Zero or set immediate if `$Y` is odd |
| `ZSNN` | `ZSNN $X, $Y, $Z` | Zero or set if `$Y >= 0` |
| `ZSNNI` | `ZSNNI $X, $Y, Z` | Zero or set immediate if `$Y >= 0` |
| `ZSNZ` | `ZSNZ $X, $Y, $Z` | Zero or set if `$Y != 0` |
| `ZSNZI` | `ZSNZI $X, $Y, Z` | Zero or set immediate if `$Y != 0` |
| `ZSNP` | `ZSNP $X, $Y, $Z` | Zero or set if `$Y <= 0` |
| `ZSNPI` | `ZSNPI $X, $Y, Z` | Zero or set immediate if `$Y <= 0` |
| `ZSEV` | `ZSEV $X, $Y, $Z` | Zero or set if `$Y` is even |
| `ZSEVI` | `ZSEVI $X, $Y, Z` | Zero or set immediate if `$Y` is even |
| `PUSHJ` | `PUSHJ X, addr` | Push registers and jump; return address in `rJ` |
| `PUSHJB` | `PUSHJB X, addr` | Push registers and jump (backward target required) |
| `PUSHGO` | `PUSHGO X, $Y, $Z` / `PUSHGO X, addr` | Push registers and jump to `$Y + $Z`; return address in `rJ` |
| `PUSHGOI` | `PUSHGO X, $Y, Z` | Push registers and jump to `$Y + Z`; return address in `rJ` |
| `POP` | `POP X, YZ` / `POP xyz` / `POP` | Pop registers and return X values (see [Register stack](#register-stack)); bare `POP` is `POP 0,0` |
| `GO` | `GO $X, $Y, $Z` / `GO $X, addr` | Jump to `$Y + $Z`; save next PC in `$X` |
| `GOI` | `GO $X, $Y, Z` | Jump to `$Y + Z`; save next PC in `$X` |
| `GETA` | `GETA $X, addr` | Get relative address into `$X` |
| `GETAB` | `GETAB $X, addr` | Get relative address (backward target required) |
| `GET` | `GET $X, Z` | Read special register Z into `$X` |
| `PUT` | `PUT X, $Z` | Write `$Z` into special register X; registers 8–18 (`rC rN rO rS rI rT rTT rK rQ rU rV`) are read-only and halt; `rG` must be 32–255 and at least `rL`; `rA` at most `#3FFFF` |
| `PUTI` | `PUT X, Z` | Write immediate Z into special register X; same limits as `PUT` |
| `SAVE` | `SAVE $X, 0` | Push the context onto the register stack; `$X` must be global and receives its address |
| `UNSAVE` | `UNSAVE 0, $Z` / `UNSAVE $Z` | Restore the context that `$Z` addresses |
| `RESUME` | `RESUME XYZ` / `RESUME` | Resume after a trip; bare `RESUME` is `RESUME 0` |
| `TRAP` | `TRAP X, Y, Z` / `TRAP X, YZ` / `TRAP XYZ` / `TRAP` | System call (see [TRAP interface](#trap-interface)); bare `TRAP` is `TRAP 0,0,0`, which halts the program |
| `HALT` | `HALT` | checksmix extension: the same as `TRAP 0,Halt,0` |
| `TRIP` | `TRIP X, Y, Z` / `TRIP X, YZ` / `TRIP XYZ` / `TRIP` | Trip to the handler at `#00` (see [User trips](#user-trips)); bare `TRIP` is `TRIP 0,0,0` |
| `SYNC` | `SYNC XYZ` / `SYNC` | Synchronize; `XYZ` from 0 to 3 has no effect in checksmix, and a larger one halts; bare `SYNC` is `SYNC 0` |
| `SWYM` | `SWYM` / `SWYM X` / `SWYM X, YZ` / `SWYM X, Y, Z` | Sympathize with your machinery (no-op) |
| `PRELD` | `PRELD X, $Y, $Z` / `PRELD X, addr` | Prefetch data; no effect in checksmix |
| `PRELDI` | `PRELD X, $Y, Z` | Prefetch data (immediate); no effect in checksmix |
| `PREGO` | `PREGO X, $Y, $Z` / `PREGO X, addr` | Prefetch for execution; no effect in checksmix |
| `PREGOI` | `PREGO X, $Y, Z` | Prefetch for execution (immediate); no effect in checksmix |
| `PREST` | `PREST X, $Y, $Z` / `PREST X, addr` | Prestore data; no effect in checksmix |
| `PRESTI` | `PREST X, $Y, Z` | Prestore data (immediate); no effect in checksmix |
| `SYNCD` | `SYNCD X, $Y, $Z` / `SYNCD X, addr` | Synchronize data cache; no effect in checksmix |
| `SYNCDI` | `SYNCD X, $Y, Z` | Synchronize data cache (immediate); no effect in checksmix |
| `SYNCID` | `SYNCID X, $Y, $Z` / `SYNCID X, addr` | Synchronize instruction and data caches; no effect in checksmix |
| `SYNCIDI` | `SYNCID X, $Y, Z` | Synchronize instruction and data caches (immediate); no effect in checksmix |

**Byte counts.** In `PRELD`, `PREGO`, `PREST`, `SYNCD` and `SYNCID`, `X` is a
count: `PRELD X,$Y,$Z` covers the `X+1` bytes from `M[$Y+$Z]` to `M[$Y+$Z+X]`.
`X` may be a byte or a register that stands for its number (see
[Operand counts](#operand-counts)).

**Loading an address.** `LDA $X,addr` needs a `GREG` base within 255 bytes below
`addr`. `SETI $X,addr` loads any address, in four tetras.

**Reach of relative addresses.** `GETA`, `PUSHJ` and the branches reach from
262144 bytes behind the instruction to 262140 bytes ahead. `JMP` reaches from
67108864 bytes behind to 67108860 ahead. The distance must be a multiple of 4.

The assembler picks the backward opcode for a target behind the instruction, so
write `GETA`, `JMP` or `BZ` for either direction. The spellings that end in `B`,
such as `GETAB`, accept only a target behind the instruction. A target that is
out of reach, misaligned or in the wrong direction is an error. To reach
farther, load the address with `SETI` or `LDA`, and jump to it with `GO`.

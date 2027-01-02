% Count placements of n nonattacking queens, one queen per row.
% Mask marks the n columns of the board throughout one search.

Mask    GREG    0
        LOC     #1000
Label   BYTE    "queens ",0
Equals  BYTE    " = ",0

        LOC     #100
        JMP     Main

Main    SET     $0,1
Board   SET     Mask,1
        SL      Mask,Mask,$0
        SUBU    Mask,Mask,1
        SET     $7,0
        SET     $8,0
        SET     $9,0
        PUSHJ   $6,Count

        GETA    $255,Label
        TRAP    0,Fputs,StdOut
        ADDU    $255,$0,'0'
        TRAP    0,Fputc,StdOut
        GETA    $255,Equals
        TRAP    0,Fputs,StdOut

% The largest answer for these eight boards has two digits.
        SET     $1,10
        PUT     rD,0
        DIVU    $2,$6,$1
        GET     $3,rR
        BZ      $2,Units
        ADDU    $255,$2,'0'
        TRAP    0,Fputc,StdOut
Units   ADDU    $255,$3,'0'
        TRAP    0,Fputc,StdOut
        SET     $255,10
        TRAP    0,Fputc,StdOut
        ADDU    $0,$0,1
        CMPU    $1,$0,8
        BNP     $1,Board
        SET     $255,0
        TRAP    0,Halt,0

% Count($0 occupied columns, $1 left and $2 right diagonal attacks).
% Each call tries every free column of the next row. A full board is one
% solution.
Count   CMPU    $3,$0,Mask
        BZ      $3,Full
        GET     $3,rJ
        OR      $4,$1,$2
        OR      $4,$4,$0
        ANDN    $4,Mask,$4
        SET     $5,0

% Pick the lowest free square with x & -x, then take it out of this row.
% The hole at $6 keeps the remaining squares and subtotal across the call.
Next    BZ      $4,Return
        NEGU    $6,0,$4
        AND     $6,$4,$6
        ANDN    $4,$4,$6
        OR      $7,$0,$6
        OR      $8,$1,$6
        SL      $8,$8,1
        OR      $9,$2,$6
        SRU     $9,$9,1
        PUSHJ   $6,Count
        ADDU    $5,$5,$6
        JMP     Next

Return  SET     $0,$5
        PUT     rJ,$3
        POP     1,0

Full    SET     $0,1
        POP     1,0

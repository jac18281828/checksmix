% The square root of 2, two ways.
%
% First, Newton's method, x <- (x + 2/x)/2 from x = 1. In 53-bit
% arithmetic it settles one unit in the last place below the correctly
% rounded root. One more correction, x - (x^2 - 2)/(2x), repairs it when
% the residual is known exactly: Dekker's product gives x*x = p + e with
% no error, and Knuth's sum (TAOCP vol. 2, 4.2.2, Theorem B) keeps what
% rounding x + d would discard. The pair hi + lo carries the root to
% about 32 decimal digits.
%
% Second, FSQRT under each of rA's four rounding modes, whose results are
% the two adjacent numbers that bracket the root. The root of 2 is
% nearer its upper neighbor, so near agrees with up; the root of 3 is
% nearer its lower one, so near agrees with down. Together they tell
% near from every other mode.
%
% rA's X bit is set by any inexact operation. Clearing rA before the
% partial products, and printing it after the product and after the
% residual, shows that no step in between rounded.
%
% Arguments travel in the globals Arg0 and Arg1; any call may overwrite
% them. Every value prints as 16 hex digits.

One     GREG    #3FF0000000000000       % 1.0
Two     GREG    #4000000000000000       % 2.0
Three   GREG    #4008000000000000       % 3.0
Four    GREG    #4010000000000000       % 4.0
Split   GREG    #41A0000002000000       % 2^27 + 1
Eps     GREG    #3E10000000000000       % 2^-30
Arg0    GREG    0
Arg1    GREG    0

        LOC     #1000
Modes   BYTE    "near ",0,0,0           % eight bytes each, in the order
        BYTE    "off  ",0,0,0           % of rA's rounding-mode field
        BYTE    "up   ",0,0,0
        BYTE    "down ",0,0,0
        LOC     #1020
Newton  BYTE    "newton ",0
        LOC     #1030
Square  BYTE    "square ",0
        LOC     #1040
Resid   BYTE    "residual ",0
        LOC     #1050
Repair  BYTE    "repaired ",0
        LOC     #1060
Fsqrt2  BYTE    "fsqrt 2 ",0
        LOC     #1070
Fsqrt4  BYTE    "fsqrt 4 ",0
        LOC     #1080
Flags   BYTE    "rA ",0
        LOC     #1090
Space   BYTE    " ",0
        LOC     #10A0
NewLine BYTE    10,0
        LOC     #10B0
Digits  BYTE    "0123456789ABCDEF"
        LOC     #10C0
HexBuf  BYTE    0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        LOC     #10E0
Fsqrt3  BYTE    "fsqrt 3 ",0

        LOC     #100
% ====================================================
% Newton. Each step about doubles the number of correct digits: once x
% and the previous x agree within 2^-29, another step cannot improve x,
% so FEQLE's tolerance rE = 2^-30 (doubled by the exponent of x) ends the
% loop.
% $0 = x, $1 = the previous x.
% ====================================================
Main    PUT     rA,0                    % round to nearest, no events
        PUT     rE,Eps
        SET     $0,One
Step    SET     $1,$0
        FDIV    $2,Two,$1
        FADD    $2,$1,$2
        FDIV    $0,$2,Two
        GETA    $255,Newton
        TRAP    0,Fputs,StdOut
        SET     Arg0,$0
        PUSHJ   $10,PutHex
        GETA    $255,NewLine
        TRAP    0,Fputs,StdOut
        FEQLE   $2,$0,$1
        BZ      $2,Step

% ====================================================
% x*x = p + e. Splitting x into 26-bit halves h + l makes every partial
% product exact. $3 = p, $4 = e.
% ====================================================
        FMUL    $3,$0,$0                % p
        FMUL    $5,Split,$0
        FSUB    $6,$5,$0
        FSUB    $5,$5,$6                % h
        FSUB    $6,$0,$5                % l
        PUT     rA,0
        FMUL    $4,$5,$5
        FSUB    $4,$4,$3
        FMUL    $7,$5,$6
        FADD    $4,$4,$7
        FADD    $4,$4,$7
        FMUL    $7,$6,$6
        FADD    $4,$4,$7                % e = ((h*h - p) + hl + hl) + l*l
        GETA    $255,Square
        TRAP    0,Fputs,StdOut
        SET     Arg0,$3
        PUSHJ   $10,PutHex
        GETA    $255,Space
        TRAP    0,Fputs,StdOut
        SET     Arg0,$4
        PUSHJ   $10,PutHex
        PUSHJ   $10,PutFlags

% ====================================================
% The residual r = 2 - x*x, still exact. $5 = r.
% ====================================================
        FSUB    $5,Two,$3
        FSUB    $5,$5,$4
        GETA    $255,Resid
        TRAP    0,Fputs,StdOut
        SET     Arg0,$5
        PUSHJ   $10,PutHex
        PUSHJ   $10,PutFlags

% ====================================================
% d = r/(2x), then x + d = hi + lo. $6 = d, $7 = hi, $8 = lo.
% ====================================================
        FADD    $6,$0,$0
        FDIV    $6,$5,$6                % d
        FADD    $7,$0,$6                % hi
        FSUB    $8,$7,$0                % the part of hi that came from d
        FSUB    $9,$7,$8                % the part that came from x
        FSUB    $8,$6,$8
        FSUB    $9,$0,$9
        FADD    $8,$9,$8                % lo
        GETA    $255,Repair
        TRAP    0,Fputs,StdOut
        SET     Arg0,$7
        PUSHJ   $10,PutHex
        GETA    $255,Space
        TRAP    0,Fputs,StdOut
        SET     Arg0,$8
        PUSHJ   $10,PutHex
        PUSHJ   $10,PutFlags

% ====================================================
% FSQRT of 2 and 3, inexact, then of 4, exact, in each mode. $0 = mode.
% ====================================================
        SET     $0,0
NextMode GETA   $255,Fsqrt2
        TRAP    0,Fputs,StdOut
        SET     Arg0,Two
        SET     Arg1,$0
        PUSHJ   $10,Root
        GETA    $255,Fsqrt3
        TRAP    0,Fputs,StdOut
        SET     Arg0,Three
        SET     Arg1,$0
        PUSHJ   $10,Root
        GETA    $255,Fsqrt4
        TRAP    0,Fputs,StdOut
        SET     Arg0,Four
        SET     Arg1,$0
        PUSHJ   $10,Root
        ADDU    $0,$0,1
        CMPU    $1,$0,4
        BN      $1,NextMode

        SET     $255,0
        TRAP    0,Halt,0

% ====================================================
% Root: Arg0 = a number, Arg1 = a mode, 0-3. Prints the mode's name, the
% number's square root in that mode, and rA.
% ====================================================
Root    GET     $0,rJ
        SLU     $1,Arg1,16              % rA's rounding mode is bits 17-16
        PUT     rA,$1
        FSQRT   $2,Arg0
        GETA    $3,Modes
        SLU     $4,Arg1,3
        ADDU    $255,$3,$4
        TRAP    0,Fputs,StdOut
        SET     Arg0,$2
        PUSHJ   $5,PutHex
        PUSHJ   $5,PutFlags
        PUT     rJ,$0
        POP     0,0

% ====================================================
% PutFlags: prints " rA ", rA and a newline.
% ====================================================
PutFlags GET    $0,rJ
        GETA    $255,Space
        TRAP    0,Fputs,StdOut
        GETA    $255,Flags
        TRAP    0,Fputs,StdOut
        GET     Arg0,rA
        PUSHJ   $1,PutHex
        GETA    $255,NewLine
        TRAP    0,Fputs,StdOut
        PUT     rJ,$0
        POP     0,0

% ====================================================
% PutHex: prints Arg0 as 16 hex digits, filling HexBuf from the right.
% ====================================================
PutHex  GETA    $0,HexBuf
        GETA    $1,Digits
        SET     $2,16
        SET     $3,Arg0
HexLp   SUBU    $2,$2,1
        AND     $4,$3,15
        LDBU    $4,$1,$4
        STBU    $4,$0,$2
        SRU     $3,$3,4
        PBNZ    $2,HexLp
        SET     $255,$0
        TRAP    0,Fputs,StdOut
        POP     0,0

% buffered_tail_stdout.mms - write "first" and a newline to StdOut with
% Fputs, then "tail" with no newline, which stdout holds in its buffer. Wait
% for one line on StdIn, so a test can close the reader of StdOut first,
% then halt with 0: the pipe error shows only when the halt flushes the tail.

        LOC     Data_Segment
        GREG    @
First   BYTE    "first",10,0
Tail    BYTE    "tail",0
Buffer  BYTE    0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
Params  OCTA    0,0

        LOC     #100
Main    LDA     $255,First
        TRAP    0,Fputs,StdOut
        LDA     $255,Tail
        TRAP    0,Fputs,StdOut
        LDA     $1,Buffer
        LDA     $2,Params
        STO     $1,$2,0
        SET     $3,16
        STO     $3,$2,8
        SET     $255,$2
        TRAP    0,Fgets,StdIn
        SET     $255,0
        TRAP    0,Halt,0

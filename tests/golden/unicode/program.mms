% Text in any script, printed as written.
%
% A string in a BYTE list assembles as its UTF-8 bytes: an ASCII
% character takes one byte, a Turkish letter such as ş two, a Chinese
% character three and an emoji four. Fputs writes the bytes up to the
% first zero, and a UTF-8 terminal shows the text. The programmer in the
% third line is two emoji joined by U+200D, which adds three bytes.
%
% The strings follow the code. GETA counts in tetrabytes, so each string
% starts on a multiple of 4.

        LOC     #100
Main    GETA    $255,Turkish
        TRAP    0,Fputs,StdOut
        GETA    $255,Chinese
        TRAP    0,Fputs,StdOut
        GETA    $255,Emoji
        TRAP    0,Fputs,StdOut
        GETA    $255,Plain
        TRAP    0,Fputs,StdOut
        SET     $255,0
        TRAP    0,Halt,0

        LOC     (@+3)&-4
Turkish BYTE    "Günaydın, şifre ığ",10,0
        LOC     (@+3)&-4
Chinese BYTE    "你好，世界",10,0
        LOC     (@+3)&-4
Emoji   BYTE    "Hello 🎉👩‍💻😀",10,0
        LOC     (@+3)&-4
Plain   BYTE    "ASCII stays ASCII",10,0

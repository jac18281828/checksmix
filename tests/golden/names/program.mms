% Names in Turkish, Chinese and emoji.
%
% A label or any other name may hold letters of any language and emoji.
% The program prints three lines, each the name of a result and its value:
% the sum of 1 to 10 (toplam is Turkish for "sum"), the factorial of 6
% (阶乘 is Chinese for "factorial") and the greatest common divisor of
% 1071 and 462.
%
% One subroutine prints each number.  It lives under a Turkish PREFIX,
% yazdır: ("print"), so the code outside calls it by its full name,
% yazdır:sayı ("print: number").  Inside the prefix, a name that begins
% with ':' is one from outside it.
%
% A GREG with the Chinese name 表 ("table") holds the address of the data
% segment, so each LDA reaches its string from that base.

son     IS      10              % the sum runs to here

toplam  IS      $1
sayaç   IS      $2              % "counter"
积      IS      $3              % "product"
数      IS      $4              % "number"
甲      IS      $5              % the two numbers of the divisor
乙      IS      $6
karşı   IS      $7              % "compare"
yuva    IS      $8              % "slot": PUSHJ keeps the registers below it
参数    IS      $9              % "argument": the subroutine reads it as $0

        LOC     Data_Segment
表      GREG    @
ToplamAdı       BYTE    "toplam ",0
阶乘名  BYTE    "阶乘 ",0
🎉adı   BYTE    "🎉 ",0
Arabellek       OCTA    0,0,0   % "buffer" for the digits of a number

        LOC     #100
Main    SET     toplam,0
        SET     sayaç,1
döngü   ADDU    toplam,toplam,sayaç
        ADDU    sayaç,sayaç,1
        CMP     karşı,sayaç,son
        PBNP    karşı,döngü
        LDA     $255,ToplamAdı
        TRAP    0,Fputs,StdOut
        SET     参数,toplam
        PUSHJ   yuva,yazdır:sayı

        SET     积,1
        SET     数,6
阶乘    BZ      数,完成         % forward to 完成 ("done")
        MULU    积,积,数
        SUBU    数,数,1
        JMP     阶乘
完成    LDA     $255,阶乘名
        TRAP    0,Fputs,StdOut
        SET     参数,积
        PUSHJ   yuva,yazdır:sayı

        SET     甲,1071
        SET     乙,462
🔁      DIVU    甲,甲,乙       % Euclid: the remainder lands in rR
        GET     karşı,rR
        SET     甲,乙
        SET     乙,karşı
        PBNZ    乙,🔁
        LDA     $255,🎉adı
        TRAP    0,Fputs,StdOut
        SET     参数,甲
        PUSHJ   yuva,yazdır:sayı

        SET     $255,0
        TRAP    0,Halt,0

% yazdır:sayı writes $0 in decimal and a newline to StdOut.  It builds the
% digits from the last to the first, at the end of Arabellek, whose last byte
% stays zero.
        PREFIX  yazdır:
değer   IS      $0              % "value"
imleç   IS      $1              % "cursor"
basamak IS      $2              % "digit"

sayı    LDA     imleç,:Arabellek
        ADDU    imleç,imleç,22
        SET     basamak,10      % the newline
        STB     basamak,imleç,0
sonraki DIVU    değer,değer,10  % "next"
        GET     basamak,:rR
        ADDU    basamak,basamak,'0'
        SUBU    imleç,imleç,1
        STB     basamak,imleç,0
        PBNZ    değer,sonraki
        SET     $255,imleç
        TRAP    0,:Fputs,:StdOut
        POP     0,0
        PREFIX  :

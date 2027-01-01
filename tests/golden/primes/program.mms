        LOC     Data_Segment
        GREG    @
Table   OCTA            % filled in below
        LOC     Table+8*25
Number  BYTE    "  ",10,0

        LOC     #100
Main    SET     $1,2            % the number to try
        SET     $2,0            % bytes of the table in use
        LDA     $3,Table
Try     SET     $4,0
Divide  CMP     $5,$4,$2
        BNN     $5,Prime        % no divisor left
        LDO     $6,$3,$4
        DIV     $7,$1,$6
        GET     $7,rR
        BZ      $7,Next         % divisible
        ADD     $4,$4,8
        JMP     Divide
Prime   STO     $1,$3,$2
        ADD     $2,$2,8
        LDA     $5,Number
        DIV     $6,$1,10
        ADD     $6,$6,'0'
        STB     $6,$5,0
        GET     $6,rR
        ADD     $6,$6,'0'
        STB     $6,$5,1
        LDA     $255,Number
        TRAP    0,Fputs,StdOut
Next    ADD     $1,$1,1
        CMP     $5,$2,8*25
        BN      $5,Try
        TRAP    0,Halt,0

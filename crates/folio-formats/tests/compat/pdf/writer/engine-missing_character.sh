#!/bin/sh
printf '%%PDF-test\n' > document.pdf
echo 'Missing character: There is no ⠵ (U+2835) in font [lmmono10-regular]:!' > document.log

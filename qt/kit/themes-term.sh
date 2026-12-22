#!/bin/sh
# Test only: the terminal's 16 colours, as text, bold, on each other and in the ways programs use them.
i=0
for n in black red green yellow blue magenta cyan white; do
  printf '\033[3%dm%-8s\033[0m \033[9%dm%-8s\033[0m \033[1;3%dm%-8s\033[0m \033[2;3%dm%-8s\033[0m \033[30;4%dm %-7s\033[0m \033[97;4%dm %-7s\033[0m\n' $i $n $i bright $i bold $i dim $i 'on it' $i 'on it'
  i=$((i + 1))
done
printf '\033[7m reverse \033[0m \033[4munderlined\033[0m \033[38;5;208morange 208\033[0m \033[48;5;236m\033[38;5;252m 252 on 236 \033[0m\n'
printf '\033[1mdiff --git a/src/main.rs b/src/main.rs\033[0m\n\033[36m@@ -1,3 +1,3 @@\033[0m fn main() {\n\033[31m-    println!("tollbooth");\033[0m\n\033[32m+    println!("open");\033[0m\n'
printf '\033[32m   Compiling\033[0m tollbooth v0.1.0\n\033[1;33mwarning\033[0m\033[1m: unused variable\033[0m\n\033[1;31merror\033[0m\033[1m: 1 test failed\033[0m\nTERMDONE\n'
# "ticks": a command that goes on for 6 s
if [ "${1:-}" = ticks ]; then
  i=0
  while [ $i -lt 60 ]; do i=$((i + 1)); echo "tick $i"; sleep 0.1; done
  echo ALLTICKS
fi

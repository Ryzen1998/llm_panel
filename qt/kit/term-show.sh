#!/bin/sh
# Test only: what the terminal has to draw (code-term.txt): colours, styles, wide characters, emoji,
# lines, blocks and links.
i=0; while [ $i -lt 16 ]; do printf '\033[48;5;%dm  \033[0m\033[38;5;%dm%02d\033[0m ' $i $i $i; i=$((i + 1)); [ $i = 8 ] && echo; done; echo
i=0; while [ $i -lt 64 ]; do printf '\033[48;2;%d;%d;%dm \033[0m' $((i * 4)) $((110 - i)) $((255 - i * 3)); i=$((i + 1)); done; echo
printf '\033[1mbold\033[0m \033[2mdim\033[0m \033[3mitalic\033[0m \033[1;3mboth\033[0m \033[4munderline\033[0m \033[4:3;58;5;1mcurly red\033[0m \033[7minverse\033[0m \033[9mstruck\033[0m \033[31;1mbold red\033[0m \033[8mhidden\033[0m|\n'
printf '|漢字|かな|한글|🚀|👍🏽|❤️|é|é|✓|→|λ|Ж|\n|12|34|56|78|90|12|34|56|78|\n'
printf '┌─┬─┐ ╔═╦═╗ ╭─╮ ┏━┳━┓ █▉▊▋▌▍▎▏ ▁▂▃▄▅▆▇█ ░▒▓ ▖▗▘▙▚▛▜▝▞▟\n│ │ │ ║ ║ ║ │ │ ┃ ┃ ┃ ⣿⣶⣤⣀⡀ ╱╲╳ != => -> ===\n├─┼─┤ ╠═╬═╣ ╰─╯ ┣━╋━┫\n└─┴─┘ ╚═╩═╝     ┗━┻━┛\n'
printf 'see https://example.com/docs?a=1 or \033]8;;https://example.org/hidden\033\\this link\033]8;;\033\\ or file:///etc/passwd\n'

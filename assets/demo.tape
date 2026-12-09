# tinydiff demo — agent editing on the left, live rail on the right.
#
# Prerequisites: vhs (https://github.com/charmbracelet/vhs), tmux, git, and
# `tinydiff` on PATH. Render from the repository root:
#
#   vhs assets/demo.tape
#
# Output: assets/demo.gif (1280x720, ~12 seconds of the rail reacting).
#
# No tmux/VHS handy? The shipped demo.gif is rendered from the real
# Ratatui buffers instead:
#
#   cargo run --example render_assets -- --demo
#   node scripts/capture-demo.mjs
#
# (needs a headless Edge/Chrome and ffmpeg on PATH; same output file).

Output assets/demo.gif
Set Shell "bash"
Set FontFamily "JetBrains Mono"
Set FontSize 15
Set Width 1280
Set Height 720
Set Padding 20
Set Theme "Catppuccin Mocha"
Set TypingSpeed 0ms
Set CursorBlink false

Hide
Type 'bash assets/demo-setup.sh'
Enter
Sleep 1200ms
Type 'tmux attach -t tinydiff-demo'
Enter
Show

Sleep 12s

Hide
Sleep 4s

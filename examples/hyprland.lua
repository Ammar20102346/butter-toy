-- Butter Toy — example Hyprland (Lua config, Hyprland 0.53+) snippet.
-- Merge these lines into your own ~/.config/hypr/hyprland.lua; do not replace
-- your configuration with this file.

-- On-demand mode (the default): one key summons / dismisses the butter.
hl.bind("SUPER + B", hl.dsp.exec_cmd("~/.local/bin/butter-toy toggle"))

-- Persistent mode: set `mode = "persistent"` in ~/.config/butter-toy/config.toml,
-- then optionally start the resident companion at login. It begins tucked into
-- the bottom-right edge and wakes when approached or toggled. If you skip the
-- autostart, the first SUPER+B launches it awake and it stays resident.
-- hl.exec_cmd("~/.local/bin/butter-toy run")

-- Optional: skip layer open/close animations for an instant pop-up.
-- hl.layer_rule({
--     name  = "butter-toy-no-anim",
--     match = { namespace = "^butter-toy$" },
--     no_anim = true,
-- })

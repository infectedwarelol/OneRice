local onerice = [[@BINARY@]]

hl.on("hyprland.start", function()
    hl.exec_cmd(onerice)
end)

hl.bind("SUPER + Home", hl.dsp.exec_cmd(onerice .. " toggle dashboard"))
hl.bind("SUPER + O", hl.dsp.exec_cmd(onerice .. " toggle dashboard"))
hl.bind("SUPER + D", hl.dsp.exec_cmd(onerice .. " toggle dashboard"))

hl.layer_rule({
    name = "onerice-switcher-instant",
    match = { namespace = "^onerice-switcher$" },
    no_anim = true,
})

local alt_keys = { "Alt_L", "Alt_R", "Meta_L" }
local switching = false
local alt_seen = false
local switcher_binds = {}
local release_watch

local function set_switching(active)
    switching = active
    alt_seen = false
    for _, bind in ipairs(switcher_binds) do
        bind:set_enabled(active)
    end
    release_watch:set_enabled(active)
end

local function finish_switching(step)
    if switching then
        set_switching(false)
        hl.dispatch(hl.dsp.event("onerice,switch-" .. step))
    end
end

local function alt_is_down()
    for _, key in ipairs(alt_keys) do
        if hl.is_key_down(key) then
            return true
        end
    end
    return false
end

release_watch = hl.timer(function()
    if alt_is_down() then
        alt_seen = true
    elseif alt_seen then
        finish_switching("commit")
    end
end, { timeout = 50, type = "repeat" })

local function switch(step)
    return function()
        if not switching then
            set_switching(true)
        end
        hl.dispatch(hl.dsp.event("onerice,switch-" .. step))
    end
end

hl.bind("ALT + Tab", switch("next"))
hl.bind("ALT + SHIFT + Tab", switch("previous"))

for _, key in ipairs(alt_keys) do
    hl.bind(key, function() finish_switching("commit") end, {
        release = true,
        ignore_mods = true,
        transparent = true,
        non_consuming = true,
    })
end

switcher_binds = {
    hl.bind("ALT + Right", switch("next")),
    hl.bind("ALT + Left", switch("previous")),
    hl.bind("ALT + Escape", function() finish_switching("cancel") end),
}
set_switching(false)

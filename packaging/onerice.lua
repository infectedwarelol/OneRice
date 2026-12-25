local onerice = [[@BINARY@]]

hl.on("hyprland.start", function()
    hl.exec_cmd(onerice)
end)

hl.bind("SUPER + Home", hl.dsp.exec_cmd(onerice .. " toggle dashboard"))
hl.bind("SUPER + O", hl.dsp.exec_cmd(onerice .. " toggle dashboard"))
hl.bind("SUPER + D", hl.dsp.exec_cmd(onerice .. " toggle dashboard"))

local function cycle_windows(forward)
    return function()
        hl.dispatch(hl.dsp.window.cycle_next({ next = forward }))
        hl.dispatch(hl.dsp.window.bring_to_top())
    end
end

hl.bind("ALT + Tab", cycle_windows(true), { repeating = true })
hl.bind("ALT + SHIFT + Tab", cycle_windows(false), { repeating = true })

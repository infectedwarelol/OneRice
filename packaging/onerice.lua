local onerice = [[@BINARY@]]

hl.on("hyprland.start", function()
    hl.exec_cmd(onerice)
end)

hl.bind("SUPER + Home", hl.dsp.exec_cmd(onerice .. " toggle dashboard"))
hl.bind("SUPER + O", hl.dsp.exec_cmd(onerice .. " toggle dashboard"))

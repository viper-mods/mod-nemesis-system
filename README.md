# Leonida Nemesis (`viper_nemesis.dll`)

A Shadow-of-Mordor-style persistent **Nemesis System** for GTA VI, requested by **bobinson**.

## Features

- **Persistent Rival Hierarchy (Saved Across Sessions):**
  Tracks 4–12 named Captains, Lieutenants, and Enforcers across four Leonida factions — **Polilla Negra (Cartel)**, **Final Chapter MC (Bikers)**, **Cash City Crew (Street Crew)**, and **Kolt & Associates (Corrupt / Mercs)** — each with a persistent name, nickname, consistent GTA VI ped model, Power Rank (`1–10`), weapon tier, Strengths, Weaknesses, and encounter history.
- **Real Combat Strengths & Exploitable Weaknesses:**
  - *Strengths:* `Armored`, `Sharpshooter`, `Ambush Master`, `Bulletproof Vest`, `Fireproof`, `Explosion Resistant`, `Relentless`.
  - *Weaknesses:* `Fear of Fire` (panics and flees near fire or flames), `Headshot Vulnerable`, `Fragile to Explosives`, `Solo Duelist` (no bodyguards), `Melee Vulnerable`, `Cowardly When Hurt` (flees below 35% health — and gets promoted if they escape!).
- **Emergent Promotions:**
  When a hostile NPC downs you in freeroam (or a Nemesis defeats or escapes you), they get promoted in the hierarchy with higher rank, tougher gear, and a bodyguard crew.
- **Dynamic Ambushes & Memory-Aware Speech Bubbles:**
  Active Nemeses hunt you across Leonida on foot or in vehicle crews, announcing themselves with dramatic banners, named red enemy map blips, and world-space speech bubbles referencing Jason/Lucia, your last district, prior kills, escapes, and scars. Ambushes are automatically suppressed during cutscenes and active story missions.
- **Cheat-Death Comebacks:**
  Defeating a Nemesis pays a cash bounty — with a configurable chance they cheat death later and return as *The Scarred*, *The Unkillable*, or *The Vengeful*.
- **In-Game Hierarchy Menu & Vendetta Hunts (`Alt+N`, rebindable):**
  Inspect every rival's dossier, Strengths, Weaknesses, and history, launch **Mark & Hunt** Vendetta missions with a live map blip and waypoint, trigger an ambush on demand, or reset the hierarchy.
- **VIper Launcher Settings UI (`nemesis-system.ui.html`):**
  Configure Ambush Frequency, Cheat-Death Chance, Max Active Nemeses, Bounty Multiplier, Speech Bubbles, Dramatic Banners, Emergent Promotions, Hotkey, and Hierarchy Reset right in VIper Launcher.

## Credits

- **VIper Community** & **bobinson**

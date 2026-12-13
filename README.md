# Underground Fight Club (VIper mod)

The story has an underground fight club in one mission. This mod opens a fight club in the same
kind of place for free roam: the La Perle warehouse by Felisa Field.

* A **Fight Club** blip on the map. The mod's menu (key assigned in the VIper launcher's Key
  Bindings tab) has **Go to the club**, **Opponent**, **Bet**, **Fight!**, **Crowd** and your
  **Record**.
* **Fights are real melee**: the opponent fights with the game's own combat AI and empty hands.
  Punch, dodge and counter with the game's normal melee controls.
* **Tiers**: Rookie, Brawler, Bruiser, Champion: more health, a bigger purse and better odds.
* **Bets**: $0 to $5,000 from your wallet. Win = purse + bet x odds. The game's wallet holds at most
  $20,000, so a fight only starts when the prize fits.
* **Rules**: knock the opponent down (at a third of their health the game floors them) to win; drop
  below 20% health and you lose. Pulling a weapon or leaving the ring is a forfeit. No police at the
  club.

What the game doesn't give us: the mission's cage, lights and crowd are mission-only. The warehouse
interior has no switchable entity sets, so the mod brings its own spectators and fights on the
open warehouse floor.

## Building

```sh
rustup target add x86_64-pc-windows-msvc
cargo build --release --locked
```

The DLL is `target/x86_64-pc-windows-msvc/release/viper_fight_club.dll`.

## License

GPL-3.0-or-later.

## Credits

- **BillZer** (`@_billzer`, [Discord](https://discord.com/users/442059664247750696)) — original Underground Fight Club request

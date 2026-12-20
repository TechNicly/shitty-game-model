# benchmark

40 random prompts, seed 1, quality tier 3 (8 game tries, 10 map draws), trained on 36 library + 46 corpus games, map model not trained yet (carved mazes), 148s. made by `cargo run -p gm_gamemodel --release -- bench 40 1 3`.

how to read it: while writing each game, the model story-checks it and has the bot play it, and retries on failure (that's the product's loop). the benchmark then plays every game again with a different seed, so a pass means it held up in a second, independent playthrough. the bot steers the player directly: it proves a game can be won, not that it's fun.

| check | rate |
|---|---|
| **pass (all checks)** | **68%** |
| written by the model | 100% |
| runs | 100% |
| bot can win | 78% |
| can be lost | 95% |
| uses the prompt's words | 100% |
| new (not a library copy) | 98% |
| depth fits | 100% |
| story checks out | 82% |
| played on a drawn map | 0% |

| prompt | depth | things | map | closest library game | novelty | bot | pass |
|---|---|---|---|---|---|---|---|
| a huge farming sim in a haunted house with sheep | small | farmer pam (npc), crow (enemy), bullet (shot), sheep (pickup) | - | western | 0.17 | Won in 15s, 1 quests | yes |
| a tiny collecting game with mimes | tiny | mime (pickup), mine (hazard) | - | moon-walk | 0.18 | Won in 20s, 0 quests | yes |
| a tiny survival game with geese | tiny | homing thing (hazard), geese (enemy), coin (pickup), mine (hazard) | - | sheep-herder | 0.37 | Won in 33s, 0 quests | yes |
| a shitty cave level with ghosts on an island | tiny | candle (pickup), ghost (enemy), front door (goal) | - | horror-keys | 0.26 | Won in 19s, 0 quests | yes |
| a huge collecting game in space with goblins | small | goblin (enemy), homing thing (hazard), space rock (enemy), prop (prop), laser (shot), cow (pickup) | - | boss-fight | 0.48 | Won in 6s, 0 quests | yes |
| a dungeon crawler where you collect clowns and avoid sharks | tiny | clown (pickup), shark (enemy), pen (goal), crawler (pickup) | - | sheep-herder | 0.35 | Lost in 23s, 0 quests | no |
| a huge collecting game in a haunted house with wizards | medium | a polite ghost (npc), candle (pickup), a rude ghost (enemy), front door (goal), wizard (enemy) | - | pirate-island | 0.34 | Lost in 31s, 0 quests | no |
| a tiny platformer level with dragons | tiny | dragon (pickup), mine (hazard), coin (pickup) | - | cave-level | 0.22 | Won in 0s, 0 quests | yes |
| shitty fallout with bananas | medium | the hermit (npc), the vault door (goal), sheriff dave (npc), banana (pickup), loose wire (hazard) | - | mall-cop | 0.37 | Playing in 240s, 0 quests | no |
| a collecting game where you collect tacos and avoid aliens | tiny | taco (pickup), alien (enemy), pen (goal), bee (pickup) | - | ghost-maze | 0.37 | Won in 60s, 0 quests | yes |
| dragons platformer level in a block world | tiny | coin (pickup), dragon (enemy), flag (goal), goal (goal) | - | cave-level | 0.23 | Playing in 240s, 0 quests | no |
| a survival game where you collect tax collectors and avoid bananas | tiny | tax (pickup), collector (enemy), banana (enemy) | - | cops-and-robbers | 0.24 | Won in 10s, 0 quests | yes |
| a shitty collecting game with vampires on an island | medium | captain one-leg (npc), map piece (pickup), vampire (enemy), treasure chest (goal), skeleton (enemy) | - | farm-sim | 0.34 | Won in 84s, 1 quests | no |
| ghosts snake game on a farm | tiny | space egg (pickup), ghost (enemy) | - | snek | 0.29 | Playing in 240s, 0 quests | no |
| a horror game where you collect sharks and avoid bananas | tiny | coin (pickup), banana (enemy), exit door (goal), shark (pickup), goal (goal) | - | cave-level | 0.42 | Won in 1s, 0 quests | yes |
| clowns platformer on a farm | tiny | gem (pickup), clown (enemy), pen (goal), fighter jet (enemy), exit (goal) | - | cave-level | 0.41 | Won in 0s, 0 quests | yes |
| cowboys platformer in the wasteland | tiny | gold nugget (pickup), cowboy (enemy), bullet (shot) | - | tower-defense | 0.33 | Won in 3s, 0 quests | yes |
| a shitty boss fight with cops in the desert | small | king meh (npc), cop (enemy), cash bag (pickup), hideout (goal), car (hazard) | - | space-station | 0.27 | Won in 0s, 1 quests | yes |
| a tiny pirate game with aliens | tiny | space egg (pickup), taxman (enemy), alien (enemy) | - | underwater | 0.31 | Won in 34s, 0 quests | yes |
| cops pirate game on the moon | tiny | cash bag (pickup), cop (enemy), hideout (goal), prop (prop) | - | cops-and-robbers | 0.30 | Won in 89s, 0 quests | yes |
| shitty fallout with rats | medium | scrap jenny (npc), the vault door (goal), rat (enemy), bottle cap (pickup) | - | space-station | 0.32 | Won in 1s, 1 quests | no |
| shitty fallout with bananas | medium | the hermit (npc), bottle cap (pickup), rad roach (enemy), the vault door (goal), goal (goal), pipe pistol shot (shot), banana (enemy) | - | pirate-island | 0.46 | Won in 1s, 0 quests | no |
| shitty fallout with tacos | medium | the hermit (npc), scrap jenny (npc), taco (enemy), bottle cap (pickup), pickup (pickup), pickup (pickup), pickup (pickup), prop (prop) | - | wasteland | 0.53 | Playing in 240s, 0 quests | no |
| a huge rpg in the desert with vampires | deep | the hermit (npc), scrap jenny (npc), elder bob (npc), vampire (pickup) | - | detective | 0.22 | Playing in 240s, 1 quests | no |
| a platformer level where you collect bananas and avoid tacos | tiny | coin (pickup), taco (enemy), flag (goal), banana (pickup), goal (goal) | - | cave-level | 0.36 | Playing in 240s, 0 quests | no |
| a cave level where you collect tax collectors and avoid mimes | tiny | tax (pickup), mime (enemy), collector (pickup), prop (prop) | - | ghost-maze | 0.35 | Won in 5s, 0 quests | yes |
| a huge shooter in the desert with tacos | small | taco (enemy), space rock (enemy), medkit (pickup), the thing (goal) | - | haunted-house | 0.45 | Won in 7s, 0 quests | yes |
| a shitty rpg with wizards in a haunted house | medium | a bard (npc), scrap jenny (npc), sheriff dave (npc), wizard (pickup) | - | detective | 0.16 | Won in 71s, 3 quests | yes |
| rats stealth game on a farm | tiny | cow (pickup), rat (enemy), pen (goal), sheep (pickup) | - | horror-keys | 0.37 | Won in 19s, 0 quests | yes |
| a shitty rpg with dragons in the desert | medium | elder bob (npc), a bard (npc), mushroom (pickup), the reactor (goal), dragon (enemy), arrow (shot), goblin (enemy) | - | fantasy-village | 0.48 | Won in 2s, 0 quests | yes |
| a boss fight where you collect tacos and avoid penguins | tiny | bee (pickup), taco (enemy), coin (pickup), penguin (enemy) | - | ghost-maze | 0.36 | Won in 17s, 0 quests | yes |
| a shitty pirate game with dragons on an island | medium | king meh (npc), npc (npc), dragon (enemy), potion (pickup) | - | mall-cop | 0.15 | Won in 73s, 2 quests | no |
| a stealth game where you collect ghosts and avoid zombies | tiny | candle (pickup), a polite ghost (npc), coin (pickup), ghost (pickup), wasp (hazard), zomby (hazard) | - | haunted-house | 0.53 | Won in 1s, 0 quests | yes |
| mimes boss fight in a maze | tiny | power pellet (pickup), mime (enemy), dot (pickup) | - | cave-level | 0.22 | Won in 4s, 0 quests | yes |
| a shitty survival game with pirates in space | tiny | pirate (pickup), homing thing (hazard) | - | dodge | 0.36 | Won in 60s, 0 quests | yes |
| a cave level where you collect ghosts and avoid clowns | tiny | ghost (pickup), bee (pickup), power pellet (pickup), coin (pickup), clown (enemy) | - | haunted-house | 0.48 | Won in 37s, 0 quests | yes |
| sharks shooter on an island | small | shark (enemy), cannonball (shot), spare part (pickup), gold nugget (pickup), treasure chest (goal), map piece (pickup) | - | western | 0.49 | Won in 1s, 0 quests | yes |
| a shitty pirate game with penguins in a city | small | pretzel lady (npc), penguin (enemy), shoplifter (enemy), the reactor (goal), lost wallet (pickup) | - | farm-sim | 0.40 | Playing in 240s, 0 quests | no |
| a tiny detective game with bees | tiny | bee (pickup), taxman (enemy), pickup (pickup) | - | jumper | 0.29 | Won in 1s, 0 quests | yes |
| a huge pirate game in a haunted house with sharks | medium | a polite ghost (npc), shark (enemy), candle (pickup), pickup (pickup) | - | mall-cop | 0.20 | Won in 35s, 2 quests | yes |

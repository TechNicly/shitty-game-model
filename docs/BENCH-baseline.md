# benchmark baseline (game model trained on 36 library games only, no map model)

40 random prompts, seed 1, library of 36 games, 24s. made by `cargo run -p gm_gamemodel --release -- bench 40 1`. the bot plays on flat ground and steers the player directly.

| check | rate |
|---|---|
| **pass (all checks)** | **57%** |
| written by the model | 100% |
| runs | 100% |
| bot can win | 70% |
| can be lost | 92% |
| uses the prompt's words | 98% |
| new (not a library copy) | 88% |
| depth fits | 100% |
| story checks out | 100% |
| played on a drawn map | 0% |

| prompt | depth | things | map | closest library game | novelty | bot | pass |
|---|---|---|---|---|---|---|---|
| a huge farming sim in a haunted house with sheep | small | sheep (npc), haunted (enemy), pipe pistol shot (shot), crater spike (hazard) | - | dragon-hunt | 0.23 | Won in 29s, 1 quests | yes |
| a tiny collecting game with mimes | tiny | mime (pickup), mine (hazard), bee (pickup) | - | cops-and-robbers | 0.35 | Won in 11s, 0 quests | no |
| a tiny survival game with geese | tiny | geese (hazard) | - | snek | 0.45 | Won in 3s, 0 quests | yes |
| a shitty cave level with ghosts on an island | tiny | cave (pickup), ghost (enemy), level (pickup) | - | cave-level | 0.21 | Lost in 18s, 0 quests | no |
| a huge collecting game in space with goblins | small | moon rock (pickup), goblin (enemy) | - | coin-dash | 0.44 | Won in 90s, 0 quests | yes |
| a dungeon crawler where you collect clowns and avoid sharks | tiny | dungeon (pickup), shark (enemy), crawler (goal) | - | sheep-herder | 0.29 | Lost in 55s, 0 quests | no |
| a huge collecting game in a haunted house with wizards | small | wizard (pickup), haunted (enemy), front door (goal) | - | horror-keys | 0.33 | Lost in 4s, 0 quests | no |
| a tiny platformer level with dragons | tiny | level (pickup), dragon (enemy), flag (goal), coin (pickup) | - | cave-level | 0.25 | Playing in 240s, 0 quests | no |
| shitty fallout with bananas | tiny | banana (pickup), the vault door (goal), bottle cap (pickup) | - | sheep-herder | 0.20 | Won in 10s, 0 quests | yes |
| a collecting game where you collect tacos and avoid aliens | tiny | alien (pickup), taco (enemy) | - | coin-dash | 0.01 | Won in 82s, 0 quests | no |
| dragons platformer level in a block world | tiny | level (pickup), dragon (enemy), block (npc) | - | block-miner | 0.27 | Won in 11s, 0 quests | yes |
| a survival game where you collect tax collectors and avoid bananas | tiny | collector (enemy), tax (enemy) | - | coin-dash | 0.29 | Won in 4s, 0 quests | no |
| a shitty collecting game with vampires on an island | tiny | map piece (pickup), vampire (enemy), treasure chest (goal) | - | cops-and-robbers | 0.30 | Won in 7s, 0 quests | yes |
| ghosts snake game on a farm | tiny | ghost (pickup), mine (hazard), front door (goal) | - | cave-level | 0.19 | Won in 120s, 0 quests | yes |
| a horror game where you collect sharks and avoid bananas | tiny | banana (pickup), shark (enemy), exit door (goal), medkit (pickup) | - | cops-and-robbers | 0.27 | Lost in 20s, 0 quests | no |
| clowns platformer on a farm | tiny | coin (pickup), clown (enemy), exit (goal), gem (pickup) | - | cave-level | 0.21 | Playing in 240s, 0 quests | no |
| cowboys platformer in the wasteland | tiny | bottle cap (pickup), cowboy (enemy), gem (pickup) | - | horror-keys | 0.30 | Won in 6s, 0 quests | yes |
| a shitty boss fight with cops in the desert | tiny | king meh (npc), cop (enemy), desert (pickup), wasp (hazard) | - | haunted-house | 0.16 | Won in 170s, 0 quests | yes |
| a tiny pirate game with aliens | tiny | alien (pickup) | - | racing | 0.38 | Won in 2s, 0 quests | yes |
| cops pirate game on the moon | tiny | cash bag (pickup), cop (enemy) | - | coin-dash | 0.12 | Playing in 240s, 0 quests | no |
| shitty fallout with rats | tiny | rat (pickup), pipe pistol shot (shot) | - | asteroid-blaster | 0.42 | Won in 120s, 0 quests | yes |
| shitty fallout with bananas | tiny | banana (enemy) | - | tag | 0.53 | Won in 1s, 0 quests | yes |
| shitty fallout with tacos | tiny | taco (pickup), jellyfish (hazard) | - | ufo-abduction | 0.47 | Won in 30s, 0 quests | yes |
| a huge rpg in the desert with vampires | small | pipe pistol shot (shot) | - | dodge | 0.46 | Playing in 240s, 0 quests | no |
| a platformer level where you collect bananas and avoid tacos | tiny | banana (goal), level (enemy), taco (goal) | - | cave-level | 0.04 | Playing in 240s, 0 quests | no |
| a cave level where you collect tax collectors and avoid mimes | tiny | level (pickup), cave (enemy), tax (npc) | - | cops-and-robbers | 0.23 | Won in 29s, 0 quests | yes |
| a huge shooter in the desert with tacos | small | desert (enemy) | - | bullet-hell | 0.59 | Won in 30s, 0 quests | yes |
| a shitty rpg with wizards in a haunted house | tiny | haunted (pickup), wizard (enemy), front door (goal) | - | cave-level | 0.14 | Won in 15s, 0 quests | no |
| rats stealth game on a farm | tiny | diamond (pickup), rat (enemy), getaway van (goal) | - | cops-and-robbers | 0.21 | Won in 33s, 0 quests | yes |
| a shitty rpg with dragons in the desert | tiny | dragon (pickup), desert (hazard) | - | coin-dash | 0.18 | Won in 32s, 0 quests | yes |
| a boss fight where you collect tacos and avoid penguins | tiny | penguin (enemy), taco (enemy), fireball (shot), bee (pickup) | - | boss-fight | 0.35 | Won in 30s, 0 quests | yes |
| a shitty pirate game with dragons on an island | tiny | dragon (enemy), map piece (pickup), jellyfish (hazard) | - | zombie-shooter | 0.36 | Won in 120s, 0 quests | yes |
| a stealth game where you collect ghosts and avoid zombies | tiny | zomby (pickup), ghost (enemy), getaway van (goal) | - | cops-and-robbers | 0.33 | Won in 120s, 0 quests | yes |
| mimes boss fight in a maze | tiny | the big one (enemy), mime (enemy) | - | coin-dash | 0.27 | Lost in 27s, 0 quests | no |
| a shitty survival game with pirates in space | tiny | pirate (hazard) | - | tag | 0.19 | Won in 30s, 0 quests | yes |
| a cave level where you collect ghosts and avoid clowns | tiny | cave (pickup), level (hazard) | - | coin-dash | 0.09 | Playing in 240s, 0 quests | no |
| sharks shooter on an island | tiny | gold nugget (pickup), shark (enemy), treasure chest (goal), medkit (pickup) | - | horror-keys | 0.43 | Won in 15s, 0 quests | yes |
| a shitty pirate game with penguins in a city | tiny | penguin (pickup) | - | tag | 0.38 | Won in 180s, 0 quests | no |
| a tiny detective game with bees | tiny | bee (pickup), taxman (enemy), the thing (goal), pickup (pickup) | - | sheep-herder | 0.31 | Won in 47s, 0 quests | yes |
| a huge pirate game in a haunted house with sharks | small | shark (goal), haunted (npc) | - | fantasy-village | 0.51 | Lost in 30s, 1 quests | no |

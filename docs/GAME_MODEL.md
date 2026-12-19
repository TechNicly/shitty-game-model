# the game model

the goal: type "shitty fallout" or "a snake game with ghosts" and get a small game you can
actually play, with rules, a goal and a way to win or lose. the game is written by a local
**game model** that learned from other games. it doesn't pick a preset and it isn't a chat
model filling in a template.

## 1. games are code: the game language

every game is a short program in a small language the engine runs (`crates/gm_game`).

```
game
tags arcade snake tiny
world 3d blocks normal normal
player walk lives 1 speed 8
trail deadly 3
kind k0 pickup ball small still speed 0 count 5 place scatter
on touch player k0 do add score 1 grow remove second spawn k0 1 scatter ;
on touch player trail do lose ;
on score 20 do win ;
name k0 "apple"
end
```

- **world**: dimensions, terrain (empty, blocks, hills, asteroids, city, maze), gravity, pace.
- **player**: how you move (walk, fly, platform), lives, speed.
- **kind**: up to 8 kinds of thing. each has a role (pickup, enemy, hazard, npc, goal, prop,
  wall, shot), a shape, a size, how it moves (still, wander, chase, flee, patrol, orbit,
  bounce, swarm), how many there are and where they go.
- **rules**: `on <event> do <effects> ;`. events: touch, every n seconds, start, talk, press
  fire, cleared (none left), score n, time n, lives 0, quest done. effects: add/sub score or
  lives, remove, spawn, win, lose, grow, speed up, slow down, respawn, say, start quest,
  shoot, make a kind chase or flee.
- **quests**: collect, defeat, reach or talk, given by an npc.
- **text** (`name`, `line`): names and dialogue. the model writes the structure; text comes
  from the library's phrases or, optionally, the local language model.

the language has a grammar the model is held to while it writes, so every program it
produces parses, refers only to things it declared, and has at least one way to win and one
way to lose.

## 2. the game model: a small transformer trained on games

`crates/gm_gamemodel`. real linear algebra, trained on this pc:

- every library game becomes a token sequence (names and text removed, so it learns
  structure, not words).
- a small decoder-only transformer (candle, cpu) learns to predict the next token of a
  game, given **condition tokens**: the game's tags and its depth.
- writing a game = sampling one token at a time with the grammar masking out anything that
  wouldn't run. a seed makes it random; the tags make it specific.
- **games from games**: a prompt's tags are mixed in the model's input. "fallout with snakes"
  conditions on both, and the model writes something between them that's in neither.
- the library is small at first, so it's grown by mutation (swap behaviours, change counts,
  add or drop rules, rename slots). every mutant is checked by the grammar first.

## 3. the scale model: how deep each kind of game goes

a ridge regression learned from the library: tags in, depth out (tiny, small, medium,
deep). depth is measured from each library game (statements, npcs, dialogue lines, quests).
snake comes out tiny; an rpg comes out deep with npcs, dialogue and quests. words like
"huge" or "quick" are tags too, so they push depth the way the library says they do. the
depth goes to the transformer as a condition token and sets how long it may write.

## 4. the library: add games and maps to improve it

- `library/games/*.game`: games in the language above, hand-written or saved from the app.
- `library/maps/*.txt`: ascii maps (`#` wall, `.` floor, `P` start, `0`-`7` kinds).
- retraining reads the whole library. adding games changes what the model writes and
  how deep it thinks each genre goes. the app has a "teach the model" button; the command
  line is `cargo run -p gm_gamemodel --release -- train`.

## 5. the benchmark

`cargo run -p gm_gamemodel --release -- bench`. it makes random but specific prompts
("a shitty snake game in a city with cops"), the model writes each game, and a bot plays it
headless. a game passes only if:

1. it parses and the engine runs it for three minutes without breaking,
2. it can be won (the bot wins, or there's a survive-to-win rule) and lost,
3. it's specific: the prompt's nouns name its things,
4. it's new: it isn't a copy of any library game (token edit distance),
5. its depth fits the scale model's call (deep games have npcs, dialogue and quests).

## what this is honestly

- the transformer is tiny (hundreds of thousands of weights) and the seed library is a few
  dozen games, so at first it mostly recombines what it has seen. that is "games from games",
  and it gets better as the library grows.
- the bot steers the player directly. it proves a game can be won, not that it's fun.
- the language is the ceiling. a game needing something the language can't say (cards,
  a board, physics puzzles) can't be made until the language grows.

# training corpus

Games translated from public collections by `tools/gamecorpus/vgdl_to_game.py`, currently the
GVGAI gridphysics set (VGDL descriptions of small arcade and puzzle games). Only games the
bot can win are kept (`cargo run -p gm_game --release --example corpus -- --prune`).

These are **training data only**. The game model learns structure from them; the app never
offers one as a game to play, and they aren't used as fallbacks or presets.

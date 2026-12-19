# The handoff: from words to worlds

The most important seam in the engine is where language becomes something the engine can run. This page describes exactly what crosses it, how each step is checked, and which research each technique comes from.

## The chain

```
player text
  -> WorldModel::interpret(text) -> Design       (gm_model: KeywordModel, or gm_infer: LlmWorldModel)
  -> gm_model::apply(current, design) -> WorldSpec  { traits, recipe }
       traits -> gm_laws::traits::compose -> Laws      (physics, clamped to the parent world's ranges)
       recipe -> gm_worldgen::generate   -> Content   (collision, 3D mesh, 2D slice)
  -> gm_physics moves bodies under Laws and collides them with Content
```

There is exactly one typed contract at each step. Nothing downstream ever sees raw model text. A future code model and map model hand off through the same types: a map model will add `gm_worldgen::Kind`s and recipes, and a code model will produce guest scripts checked by a grammar of the guest API, exactly as the language model is checked today.

## How the language model is kept truthful

**1. Constrained decoding: invalid answers are impossible, not just filtered.**
The model must answer in a small language: engine words separated by `, `, at most one per group (`gm_infer::AnswerGrammar`). At every generated token, the engine masks out every token that would break that language and takes the best remaining one. The end-of-answer token is only allowed once the answer is complete. So the model can't invent a word, repeat a group, or ramble, and it never spends time on text that would be thrown away.
Research: grammar-constrained decoding, e.g. Willard and Louf 2023 ("Efficient Guided Generation for Large Language Models", the Outlines library), Geng et al. 2023 ("Grammar-Constrained Decoding for Structured NLP Tasks without Finetuning"), and Dong et al. 2024 ("XGrammar").

**2. The answer goes through the same parser as typed words.**
The constrained answer (e.g. `rolling hills, low-g, slow, drifty`) is read by the keyword parser, so the model and the player share one vocabulary and one meaning for every word. A test checks that every complete answer the grammar allows parses with no unknown words.

**3. An honest confidence score.**
Confidence is the geometric-mean probability the model gave its own answer tokens, normalised over the whole vocabulary before masking. If the model wanted to say something outside the allowed words, confidence drops. The UI shows it ("82% sure") and adds "not very sure: check the chips" below 35%. It's a useful signal, not a calibrated guarantee: on the held-out set below, one wrong answer still scored 83%.
Research: token probabilities as a self-knowledge signal, e.g. Kadavath et al. 2022 ("Language Models (Mostly) Know What They Know").

**4. Explicit words beat the model; associations don't.**
`gm_model::read_explicit` reads only what the player stated outright: exact engine words (`2d`, `low-g`, `city`), fixed phrases (`low gravity`), negations (`no gravity`), seeds and rerolls. Those override the model. Loose associations (`planet` suggesting gravity) and typo guesses never override it. Seeds and rerolls only ever come from the player.

**5. Deterministic.**
Greedy decoding: the same text gives the same world on every machine with the same model file.

**6. Round-trip truth tests.**
A world's own summary ("block world · seed 7 · 3d, gravity, arcade, sticky") must read back as exactly that world (`summaries_round_trip_exactly`), and every engine word must read as itself (`every_trait_word_reads_as_itself`). This caught a real bug: `empty` meant both "empty world" and the `vacuum` trait, so a model answering `empty` would have silently got vacuum.

## How it's kept fast

**Prefix caching.** The instructions, vocabulary and worked examples (several hundred tokens) are identical for every request. They're read once when the model loads, and the attention cache is kept; each request copies that cache (the weights are shared, not copied) and only processes the player's words plus the answer. On this dev PC: about 6.5 s per request without it, about 1.5 s with it, plus about 9 s once at load, in the background.
Research: prompt and prefix caching as used by vLLM (Kwon et al. 2023, "PagedAttention") and SGLang (Zheng et al. 2024, "RadixAttention").

**Pre-filtered vocabulary.** Only tokens made entirely of answer characters (lowercase letters, digits, space, comma, hyphen) are ever checked against the grammar, and tokens that can't beat the current best are skipped before the check.

**Never blocks the game.** The model runs on its own thread (`gm_infer::Worker`). The live preview while typing is the instant keyword reading; pressing enter asks the model. Text entered while the model is still loading is answered by keywords immediately and refined by the model once it's ready.

## How it improves with use

**Corrections become worked examples.** When the model builds a world and the player changes a chip within two minutes, the engine records "this description meant this world" (`gm_infer::add_learned`): the answer must be valid in the answer language, the text is sanitised, a newer correction replaces an older one for the same text, and at most 24 are kept. They're saved to `models\learned.tsv` and added as the last worked examples in the prompt, where they count most, and the prefix cache is rebuilt with them. Nothing is retrained and nothing leaves the PC. This is in-context learning from feedback.

**Answers are remembered.** A description the model has already read (ignoring case and spacing) is answered instantly from a cache, which is cleared whenever a new correction is learned.

**The quality slider gates it.** At `shitty` and `low` the model isn't loaded at all; at `good` and `best` it is.

## Measured (dev PC, CPU only, Qwen2.5 1.5B Instruct Q4_K_M)

Held-out descriptions, none of them in the prompt's worked examples (`cargo test -p gm_infer --release -- --ignored --nocapture`):

| Description | World chosen | Right? |
|---|---|---|
| a slow afternoon on a red desert planet | block world (83% sure) | no |
| a lonely trek across dunes | rolling hills | yes |
| skyscrapers and traffic | city | yes |
| downtown at night | city | yes |
| a world made of stacked cubes | block world | yes |
| a chunky pixel world you can dig in | block world | yes |
| weave between floating space rocks | asteroid field | yes |
| nothing at all, just stars | empty | yes |

7/8 correct, about 1.5 s per request. Add new cases here when the model or prompt changes, and keep the test's pass bar honest.

## Privacy

`gm_infer` has no networking dependency (a test checks its manifest), the tokenizer is built without its download feature, and model files are only read from local folders. The only download is `scripts\get-model.ps1`, which the player runs themselves.

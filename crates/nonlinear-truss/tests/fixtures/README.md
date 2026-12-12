# TrussPy reference results

Each `*.json` holds a `model` (in this crate's input format) and the `expected` results that
[TrussPy](https://github.com/adtzlr/trusspy) 3.0.1 produced for it; `tests/parity.rs` checks
that the port follows the same equilibrium path.

| Fixture | What it exercises |
|---|---|
| `nta_a` | 3D truss, elastic, adaptive step width (TrussPy example NTA(A)) |
| `adv_a` | space truss with 12 bars (TrussPy example ADV(A)) |
| `e10x` | four load steps, elastic-plastic bars, `xlimit` per step (TrussPy example 10x) |
| `von_mises` | shallow two-bar truss: limit point and snap-through, `xlimit` |
| `von_mises_plastic` | the same with plastic bars and a fixed (displacement) control component |
| `stiffness_example` | one increment with areas set per element (TrussPy `test_stiffness_function`) |

To regenerate them (Python with `trusspy`, `numpy`, `scipy`, `matplotlib` and `imageio`):

```bash
python crates/nonlinear-truss/tests/fixtures/gen_fixtures.py crates/nonlinear-truss/tests/fixtures
```

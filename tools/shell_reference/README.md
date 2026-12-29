# Shell reference for cold-formed channels

The independent check of [RFC 0020](../../docs/rfcs/0020-cold-formed-members.md), section 3.3, in one
Python script: the critical load and the collapse load of lipped channels in uniform compression,
with shell elements in CalculiX.

It needs Python 3 with NumPy, and CalculiX 2.21 as `ccx` in the path (`apt install calculix-ccx`).

```bash
# critical load of Ue 300x85x25x2.00 with one half-wave of 1015.9 mm: 106.2 kN
python3 shell_reference.py buckling 300 85 25 2 1015.9
# collapse load of Ue 300x85x25x4.75, local half-wave of 241.05 mm: 489.3 kN
python3 shell_reference.py collapse 300 85 25 4.75 627.4 241.05 --level 95 --local-sign -1
# every section again, which takes hours
python3 shell_reference.py table ../../crates/cold-formed/tests/data/shell.csv
```

The results are in `crates/cold-formed/tests/data/shell.csv`, which the tests of the crate read. The
half-wavelengths come from the finite strip method, and the loads of the model are its own.

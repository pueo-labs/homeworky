Title: Undergraduate STEM Problem Set: Damped Driven Oscillator and Merge-Sort Complexity
Course: Physics 301 & Computer Science 240
Name: ___________  Date: ___________

Complete both parts cleanly with explicit boundary conditions, units, and edge-case reasoning.

Part 1: Classical Mechanics (Damped Driven Harmonic Oscillator)
1. Consider a damped harmonic oscillator of mass `m`, natural frequency `omega_0`, and damping constant `gamma > 0`, driven by `F(t) = F_0 cos(omega * t)`. Derive the steady-state amplitude `A(omega)` using complex impedance / phasors, showing every algebraic step and checking dimensions.
2. Explain physically why the resonance peak frequency shifts slightly below `omega_0` as damping `gamma` increases, and state the condition under which a real peak exists (`omega_0^2 > gamma^2 / 2`).

Part 2: Algorithms and Python Verification
3. Prove by strong induction or the Master Theorem that bottom-up or top-down Merge Sort runs in `Theta(n log n)` worst-case comparisons for all `n >= 1`. Explicitly state the base case `n = 1` and why splitting handles odd `n`.
4. Write a concise, readable Python implementation `merge_sort(items)` that preserves stability (does not reorder equal keys) and handles empty and single-element lists cleanly.

Rubric:
| Criterion | Weight |
| --- | --- |
| Rigorous steady-state derivation, dimensions, and peak-shift physics | 45% |
| Complete recurrence proof with base case and odd-n handling | 30% |
| Stable Python implementation and edge cases | 25% |

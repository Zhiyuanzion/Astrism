---
name: improve-codebase-architecture
description: Identify architecture improvements that simplify interfaces and reduce coupling.
---

# Improve codebase architecture

Find valuable candidates, not reasons to rewrite everything. Start from the user-named pain point or recently changed areas. Read the relevant glossary or architecture decisions if present; do not scan unrelated projects.

Use a deep-module lens: a small interface should hide substantial complexity. Prefer changes that localize related behavior, reduce the number of places a developer must inspect, and make behavior testable through a real interface. Apply the deletion test: would removing a wrapper merely move complexity into callers? Avoid speculative abstraction, duplicated state, and layers that only forward calls.

Inspect actual dependencies, call paths, and tests. Present a short prioritized set of candidates with:
- involved files, concrete friction, and why it matters;
- proposed simpler direction, expected impact, and tradeoffs;
- a before/after depiction where it clarifies behavior;
- which real behavior to verify and relevant existing architectural decisions.

Use Iris if available and a visual would help; a concise text report is also valid. Do not require a browser, HTML file, external CDN, or additional skill. Recommend one candidate and let the user choose before a broad refactor. If the user already authorized a focused refactor, proceed within that scope.

<!-- Adapted for Astrism from https://github.com/mattpocock/skills/blob/558baad362af1352fb24c7998d758ba15ed8d581/skills/engineering/improve-codebase-architecture/SKILL.md

MIT License

Copyright (c) 2026 Matt Pocock

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
-->

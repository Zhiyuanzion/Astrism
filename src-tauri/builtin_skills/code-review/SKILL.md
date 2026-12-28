---
name: code-review
description: Review code changes against the requested behavior and repository standards.
---

# Code review

Review the requested diff from its stated base. For example, use the current worktree changes when reviewing uncommitted work; for a branch or PR, determine the actual comparison base and include relevant untracked files. Do not mutate the worktree just to review it.

Evaluate two independent axes:
- **Specification / behavior:** missing or incorrect requirements, regressions, edge cases, unexpected side effects, and changes outside the requested scope. Use the actual issue, plan, or user instructions where available. Say if no specification was provided.
- **Engineering / standards:** documented project conventions, correctness, reliability, meaningful performance or security issues, and maintainability. Treat design smells as heuristics rather than universal prohibitions; do not enforce naming taste over project conventions.

Explore both axes independently; when substantial and independent and delegation is available and appropriate, use parallel read-only reviewers. Otherwise perform both checks directly. No extra setup tool or issue tracker is required.

Report concrete findings with severity, exact file/line or diff reference, triggering scenario, expected and actual behavior. Prefer actionable findings over stylistic nitpicks. Distinguish verified bugs from hypotheses. Separate the two axes when helpful, avoid duplicate findings, and state coverage or test limits. Review alone never authorizes edits, commits or publication.

<!-- Adapted for Astrism from https://github.com/mattpocock/skills/blob/558baad362af1352fb24c7998d758ba15ed8d581/skills/engineering/code-review/SKILL.md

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

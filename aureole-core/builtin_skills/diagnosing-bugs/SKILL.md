---
name: diagnosing-bugs
description: Reproduce, isolate and fix real bugs or performance regressions.
---

# Diagnosing bugs

Use this playbook when a real bug or performance issue needs investigation. Adjust depth to the task rather than executing every step ritualistically.

1. Establish the user's observed symptom and a feedback loop (small fixture, failing test, command, real UI action, or measurement). Check that it reproduces the reported bug. If reproduction is blocked, report what evidence is missing rather than manufacturing a failure.
2. Reduce the scenario while preserving the symptom. Inspect relevant code and rank plausible causes with predictions that distinguish them. For obvious bugs, a single well-supported cause may suffice.
3. Use targeted probes, debugger, or measurements. Change one variable at a time. For performance, measure a baseline before proposing an optimization; record the environment and the actual metric.
4. When a regression test can exercise the real failing behavior, show it fails, make the smallest appropriate fix, and show it passes. Avoid tests that merely freeze incidental implementation details. If no suitable seam exists, explain the gap and verify at the nearest real boundary.
5. Re-test the original scenario, clean temporary instrumentation and artifacts, and summarize the cause, fix and verification limits.

Use the available tools and normal approvals. A successful fix need not modify a file if investigation proves the original behavior is already correct. Never claim a live test was run when only static inspection or mocked I/O was available.

<!-- Adapted for Astrism from https://github.com/mattpocock/skills/blob/558baad362af1352fb24c7998d758ba15ed8d581/skills/engineering/diagnosing-bugs/SKILL.md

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

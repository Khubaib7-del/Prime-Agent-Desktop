# Learning path from first program to agent engineering

Start with the first row. The linked teaching materials are free to read or watch. Paid certificates, hosted inference and GPU rentals are optional. A Windows computer with a local editor and offline fixtures is enough for the projects below. Do not use a live account or key to practice automation.

## First seven days

1. Watch the opening functions and variables lecture in [CS50P](https://cs50.harvard.edu/python/). Print a task title and completion flag.
2. Read input, reject empty titles and save three tasks in a list.
3. Add a loop to select a task and change its status. Explain what state means in your own words.
4. Write the tasks to a JSON file. Reopen the program and restore the last selected task.
5. Test a missing file, invalid data and a duplicate title. Give tasks stable IDs.
6. Create a local Git repository, inspect a diff and undo a deliberate mistake on a practice branch.
7. Record a short walkthrough showing one success and one failure. Explain which evidence proves the program restored the right task.

## Curriculum

Use each project as a checkpoint. Spend at least as much time building as watching. One reasonable weekly schedule is two hours of lectures, four hours of practice and one hour of debugging notes and review. Progress depends on the checkpoint, not a fixed calendar.

|Order|Free course, playlist or text|Practice project and passing check|
|---|---|---|
|1. Programming|[Harvard CS50P](https://cs50.harvard.edu/python/) lectures and problems|Complete the task tracker with functions, exceptions, files and tests. Explain every line.|
|2. Developer tools|[MIT Missing Semester](https://missing.csail.mit.edu/) shell, Git and debugging. [Pro Git](https://git-scm.com/book/en/v2) chapters 1–3|Create a branch, resolve a conflict and find the commit that broke a fixture. Translate shell examples into PowerShell as needed.|
|3. Computer science|[Harvard CS50x](https://cs50.harvard.edu/x/) C, algorithms, memory, structures and SQL|Implement search over task titles. Compare linear lookup and a sorted index. Explain the time and memory tradeoff.|
|4. Data|[SQLBolt](https://sqlbolt.com/) exercises|Store projects, tasks and attempts separately. Query unfinished tasks without counting repeated attempts twice.|
|5. Rust basics|[Rust Book](https://doc.rust-lang.org/book/) chapters 1–11 and [Rustlings](https://rustlings.rust-lang.org/)|Port the tracker. Use enums for terminal states, Result for errors and tests for ownership-sensitive behavior.|
|6. Systems|[Operating Systems: Three Easy Pieces](https://pages.cs.wisc.edu/~remzi/OSTEP/) processes, concurrency and persistence. Rust Book chapters 13–17|Explain a process versus a thread and a lock. Simulate a crash during save. Recover the prior consistent copy.|
|7. Asynchronous Rust|[Tokio tutorial](https://tokio.rs/tokio/tutorial) tasks, channels, select and shutdown|Build a bounded event stream. Cancel while the consumer is slow. No lost terminal outcome and no late update in a new task.|
|8. UI and accessibility|[GPUI](https://gpui.rs/), [W3C labels](https://www.w3.org/WAI/tutorials/forms/labels/) and [shadcn/ui](https://ui.shadcn.com/docs/components) for patterns|Build a keyboard-operable task list. Restore focus after closing details. Test scaling, long names and reduced motion. Use the repo's pinned GPUI APIs for real patches.|
|9. Protocols|[ACP setup](https://agentclientprotocol.com/protocol/v1/session-setup), [content](https://agentclientprotocol.com/protocol/v1/content) and [tools](https://agentclientprotocol.com/protocol/v1/tool-calls)|Draw the flow from input to result. Replay a synthetic tool update twice and avoid a duplicate action.|
|10. Retrieval|[Stanford Introduction to Information Retrieval](https://nlp.stanford.edu/IR-book/) chapters 1, 6 and 8|Index 20 public documents. Label ten questions, measure recall at five and fix a stale index after a rename.|
|11. Native automation|[Windows pseudoconsoles](https://learn.microsoft.com/en-us/windows/console/pseudoconsoles), [Playwright actionability](https://playwright.dev/docs/actionability), [UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-uiautomationoverview)|Read output from a local terminal, inspect your own test page and stop safely when a disposable test window loses focus.|
|12. Applied design|[Godot first 2D game](https://docs.godotengine.org/en/stable/getting_started/first_2d_game/index.html)|Make one small interaction feel different by changing acceleration or feedback. Describe the change in plain language and test it with another person.|
|13. ML foundations|[3Blue1Brown linear algebra](https://www.3blue1brown.com/topics/linear-algebra) and [Karpathy Zero to Hero](https://karpathy.ai/zero-to-hero.html) in order|Implement a tiny gradient calculation. Explain tokenization, loss and why an apparently fluent answer can be wrong.|
|14. Language-model apps|[Full Stack LLM Bootcamp](https://fullstackdeeplearning.com/llm-bootcamp/) and [Hugging Face Agents Course](https://huggingface.co/learn/agents-course/en/unit0/introduction)|Build a mock tool loop with a hard step cap. Add a tool failure, a clarification and a verifiable end condition. Use recorded inputs if a lesson requires compute.|
|15. Evaluation and RL|[Hugging Face Deep RL Course](https://huggingface.co/learn/deep-rl-course/en/unit0/introduction), [Prime Verifiers](https://www.primeintellect.ai/blog/verifiers-v1) and [research notes](research.md)|Implement a tiny tabular agent in a toy environment. Show a reward shortcut, then fix the evaluator. Explain the difference between stored memory, a revised prompt and trained weights.|
|16. Engineering practice|[Contribution checks](verification.md) and [Prime Agent contribution policy](https://github.com/PrimeIntellect-ai/prime-agent/blob/main/CONTRIBUTING.md)|Write a minimal reproducible bug report, a regression test, a measured before/after comparison and a rollback. Practice locally first.|

## Capstone

Build a standalone task inspector over synthetic events. It must restore the same draft, display multiple workers, preserve a user's scroll position, refuse an expired approval and produce a short evidence report after interruption. Re-run with duplicated events and a disconnected worker. Record the failing trace, correction, test and remaining limitation.

You can start reviewing documentation and reproducing UI defects after stages 1–3. Begin small Rust changes after stages 5–7. Learn the ML stages alongside product work. No single course covers professional engineering. A useful readiness test is whether you can explain a design, predict how it fails, reproduce the failure and demonstrate a fix without relying on the model's assurance.

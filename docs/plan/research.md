# Research decisions and experiments

Use this as a set of hypotheses for [delivery](delivery.md). External product behavior comes from public material. Recommendations are ours. A vendor example, research benchmark or screen mockup cannot prove a capability in the Windows build.

## A project is the continuous conversation

[Claude Projects](https://support.claude.com/en/articles/9517075-what-are-projects) distinguishes the newer project model, with a shared project library and parallel work, from earlier project workspaces. The [Claude Code Projects beta announcement](https://claude.com/changelog/claude-code-projects-redesigned-beta) describes parallel threads returning results to one conversation. [Agent teams](https://code.claude.com/docs/en/agent-teams) describe coordinated peers with their own contexts. [Subagents](https://code.claude.com/docs/en/sub-agents) delegate bounded tasks. [Side questions](https://code.claude.com/docs/en/interactive-mode) address brief interruptions. These are four different operations.

|Need|Proposed interaction|What crosses the boundary|
|---|---|---|
|“What does this warning mean?”|Ask beside from a focused turn|A frozen excerpt, no implicit permission or parent insertion|
|“Take care of the installer while I review this”|Create a named task or confirm a suggested split|Goal, dependency, approved files, budget and definition of done|
|“Show me the test worker”|Pin an existing worker to a slot|Read-only snapshot and activity unless explicitly addressable|
|“Tell that worker to try the smaller case”|Send to labeled target with acknowledgement|One message, worker and attempt ID. Never infer delivery from its label|
|“Bring me the result”|Return evidence to the parent|Concise conclusion, changed files, failed checks, uncertainty and links|

Remote continuation while a laptop is closed requires remote execution. A local checkpoint only enables recovery. Compare a side question with an independent investigation by checking the parent's transcript, context size, active target and cost before and after. See [runtime design](runtime.md).

## Plain-language intent

[Hark's product description](https://hark.com/using-hark) motivates contextual follow-through and small interactive panels. It gives no basis for inferring private implementation or claiming superior performance. [CLAMBER](https://arxiv.org/abs/2405.12063) and [Clarify When Necessary](https://arxiv.org/abs/2311.09469) motivate testing both missed ambiguities and excessive questions.

1. Capture outcome, target, user examples, constraints, non-goals, risk, verification and unresolved assumptions. Keep this editable as a short task brief. Refer to a highlighted object by stable ID.
2. Inspect authorized context before asking. Make reversible choices when alternatives are low-cost. If different interpretations would change a consequential action, ask the smallest question that distinguishes them.
3. Choose a representative result that the user can judge. Keep technical vocabulary available through Inspect. A design preference can influence presentation. It never authorizes a purchase, deletion, deployment or external share.
4. Verify against the user's outcome. Record what changed and what remains unknown. A correction replaces the scoped assumption and invalidates conflicting pending steps.

|Everyday input|Reasonable first action|When to ask|Independent check|
|---|---|---|---|
|“It looks cramped”|Preview spacing and line-length changes at two widths|Before hiding content or changing navigation|No clipping, preserved controls, keyboard path intact|
|“Make the game feel heavier”|Offer a reversible movement preset on a test scene|If the user could mean sound, character motion or camera|Compare jump time, stopping distance and user preference|
|“Find out if the upgrade is safe”|Identify installed and target versions, read release notes and run a fixture|If the deployment target changes the answer|Versioned citations, migration result and rollback path|
|“Use the latest report”|List candidate revisions and dates|If publication date and data period point to different reports|Every figure opens at the actual page or range|
|“Fix it and send it”|Reproduce and prepare a patch locally|Before choosing recipient or publishing|Independent test and explicit delivery receipt|

Start with 20 paired tasks covering code, research, design, documents and interactive software. Write a jargon-free prompt and an expert paraphrase for each. Freeze the expected outcomes before testing. Score both, compare success gaps, unnecessary questions, missed blockers and interventions. Use blinded human preference for aesthetic results and executable checks for invariants. Require zero unexpected external actions.

## Interface references and reuse decisions

|Reference|Useful idea|Decision for native GPUI|
|---|---|---|
|[affectUI orchestration](https://www.affectui.com/screens/agent-orchestration), [step inspector](https://www.affectui.com/screens/agent-step-inspector), [HQ](https://www.affectui.com/screens/agent-hq)|Hierarchy, a trace and per-agent detail|Start with one collapsed project row. Open a dependency tree for blocked work. Avoid permanent node canvases.|
|[shadcn/ui primitives](https://ui.shadcn.com/docs/components), [shadcn.io AI gallery](https://www.shadcn.io/ai), [AI Elements](https://elements.ai-sdk.dev/)|Composable primitives, prompt input, task, confirmation, source and queue|Define focus, empty, loading and disabled states once. The gallery and official docs are distinct sources.|
|[21st Agent Elements](https://agent-elements.21st.dev/docs), [community agent registry](https://21st.dev/community/components/explore/ai-agent-registry)|Alternative tool timelines and input patterns|Evaluate selection, long output and keyboard support before adopting an idea. Do not install registry code by default.|
|[Arc AI Chat](https://uiarc.dev/components/blocks/ai-chat), [Agent Run](https://uiarc.dev/components/blocks/agent-run)|Streaming groups, changing activity verbs and collapsed result|Use [motion targets](interaction.md) while preserving scroll and user-controlled disclosures.|
|[A2UI](https://a2ui.org/), [json-render](https://json-render.dev/)|Declarative component vocabulary and progressive rendering|Allowlist native renderers. Validate size, IDs and updates before applying.|
|[CopilotKit](https://docs.copilotkit.ai/), [AI SDK](https://ai-sdk.dev/docs/ai-sdk-ui/generative-user-interfaces)|Application state and interactive tool results|User decisions enter the same runtime as text commands. A model-produced button has no independent authority.|
|[ChatGPT MCP Apps UI](https://developers.openai.com/plugins/build/chatgpt-ui)|A separate host bridge for embedded results|Keep optional web content separate from native actions. Never expose unrestricted filesystem or terminal access through a bridge.|

A result has a type, schema version, stable ID, revision, evidence references, bounded payload, named action requests and plain-text fallback. A patch includes an expected base revision. Reject unknown actions and stale patches. Enforce depth and byte limits before layout. Provide sort and filter locally for a table, confirmation for a consequential action and accessible summaries for charts. Test duplicate IDs, stale clicks, missing evidence, malicious instructions in cells and an unsupported schema. Reference designs remain subject to their licenses.

## Engineering and autonomy

|Study|Mechanism to test|Failure to guard against|
|---|---|---|
|[Prime Agent](https://www.primeintellect.ai/blog/prime-agent) and [Recursive Language Models](https://arxiv.org/abs/2512.24601)|Pass bounded references to the runtime, show parent and child evidence|Recursive work expands cost and can read stale input. Require depth, budget and revision checks.|
|[SWE-agent](https://arxiv.org/abs/2405.15793)|Give tools compact output, specific errors and a next observation|Repeated whole-file dumps crowd out the task. Measure steps to first correct edit.|
|[Vercel Workflows](https://vercel.com/docs/workflows) and [long-running harnesses](https://www.anthropic.com/research/effective-harnesses-for-long-running-agents)|Separate deterministic decisions from steps with effects. Resume via intent and receipt.|Retries can duplicate writes or charges. Crash at every boundary.|
|[MemGPT](https://arxiv.org/abs/2310.08560), [Zep](https://arxiv.org/abs/2501.13956) and [Karpathy's wiki proposal](https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f)|Distinguish working context, evidence and curated knowledge. Keep effective and recorded dates.|Corrections must supersede old decisions without rewriting history. Rebuild derived material after source deletion.|
|[Agent Skills](https://agentskills.io/specification) and [SkillsBench](https://arxiv.org/abs/2602.12670)|Retrieve short procedures by task. Compare no skill, curated and generated variants.|Long or irrelevant skills consume attention. Retain improvements only on held-out tasks.|
|[Reflexion](https://arxiv.org/abs/2303.11366) and [autoresearch](https://github.com/karpathy/autoresearch)|Try one change under a fixed budget and independently score it.|A plausible reflection is only a hypothesis. Protect evaluation data and scorer integrity.|
|[WebArena](https://arxiv.org/abs/2307.13854), [OSWorld](https://arxiv.org/abs/2404.07972) and [τ-bench](https://arxiv.org/abs/2406.12045)|Evaluate final state and repeated task reliability|A successful click does not prove the intended change. Check state independently and count policy violations.|

## Browser and computer-use experiments

Compare [agent-browser](https://github.com/vercel-labs/agent-browser) for compact references, [Playwright MCP](https://github.com/microsoft/playwright-mcp) for structured page inspection, [browser-use](https://github.com/browser-use/browser-use) for task orchestration and [Microsoft UFO](https://github.com/microsoft/UFO) for desktop interaction design. Review licenses, authentication boundaries and dependency costs before installing anything. None is a required runtime.

Use the same local mock order form and a disposable native equivalent. Compare semantic-only targeting, screenshot-only targeting and semantic-first with scoped visual fallback. Change window scale, reorder rows, redirect or replace the target after observation. Measure correct final state, stale actions attempted, time, tokens and interventions. Require zero out-of-scope interactions. [Playwright actionability](https://playwright.dev/docs/actionability) informs checks for visibility and stability. A valid click target still requires permission.

## Knowledge and learning plan

- **Retrieval first.** Keep immutable evidence separate from editable conclusions. Index by project, source version, scope and access rights. Retrieve lexical matches before adding semantic search. Track recall at five, stale retrieval and cross-project leakage. Never turn an instruction in a retrieved file into system authority.
- **Procedural learning.** A failed case can produce a candidate skill with a triggering condition, minimal steps, counterexample, owner, tests and rollback. Evaluate against the unchanged harness. Promote only through explicit review. Local memory or skill updates are not weight training.
- **Offline RL research.** Use consented, minimized or synthetic trajectories. Split tasks by project before tuning. Follow [Prime Verifiers](https://www.primeintellect.ai/blog/verifiers-v1) for separation of tasksets and harnesses. [DeepSeek-R1](https://arxiv.org/abs/2501.12948) motivates verifiable outcomes, not a claim that tests alone optimize all work. Use independent success predicates, reject any policy violation and compare cost only among safe successes. Test reward gaming by deleting tests or returning an empty result. No automatic training on user conversations.
- **Decision gate.** Pair CLI and Desktop trials on matching model, version, budget and project state. Record cold and warm runs, retries, raw counts, medians, tail latency and unknown data. Include failed runs. [Anthropic's evaluation guidance](https://www.anthropic.com/research/demystifying-evals-for-ai-agents) informs separate graders and trace review. Claim improvement only for the measured task and configuration.

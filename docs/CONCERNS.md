# Concerns

## Global Script Declarations (`coqui:global-script-decl`) and Restricted Audiences

Notes with `coqui:global-script-decl` set to `true` are evaluated in a shared, privileged environment to populate global `def`, `def-xml`, and `def-css` definitions across the vault.

- **Vault reads:** Global scripts are evaluated with no vault, so the queries below find nothing there. What is left of the risk is text written in the note itself.
- **Risk (before that):** If a global script note runs vault queries (e.g. `note-query`, `note`, `field`) at top level and binds the results into a global `def`, those values could be baked into the shared base environment. When a restricted audience (such as MCP or LLM chat via `audience::Restricted`, where notes are gated by `coqui:permissions`) renders a note, it could indirectly observe or leak data from notes it does not have permission to access.
- **Mitigation / Future Direction:** Keep global script declaration notes limited to pure tag/helper/style definitions, or eventually evaluate/filter global script declarations per audience (or restrict vault reads during global prelude construction).

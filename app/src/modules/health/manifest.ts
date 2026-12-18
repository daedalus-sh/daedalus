import type { ModuleManifest } from '../../lib/modules/manifest'

export const manifest = {
  id: 'health',
  label: 'Health',
  lede: 'One person’s record, and the services that feed what they eat and how they train.',
  order: 35,
  section: 'Services',
  // Shaped to Record, which opens by default.
  boardSpans: [12, 12, 12, 12],
  // A tab per subject, in the order a body is read: the record that holds
  // everything measured, then what feeds it. Food eaten and training done are
  // the pages of the tool servers that read them, which bring their own tabs
  // (and the rule before them) with their modules.
  tabs: [
    {
      id: 'record',
      label: 'Record',
      // Every piece gatus can probe: the app, the relay, the knowledge base
      // and its library manager (the context gateway and the MCP server have
      // no webApp of their own).
      probes: ['getbased', 'getbased-relay', 'getbased-rag', 'getbased-library'],
      boardSpans: [12, 12, 12, 12],
      nix: 'getbased',
    },
    // Grocy and the MCP server that puts it on the gateway: one subject, so
    // one tab, shown while either half is.
    {
      id: 'pantry',
      label: 'Pantry',
      probe: 'grocy',
      boardSpans: [8, 4, 12, 12],
      nix: ['grocy', 'grocy-mcp'],
    },
  ],
} as const satisfies ModuleManifest

import type { Registration } from './dns'

// Network › DNS, the registration: the domain's registry record over RDAP —
// the failure nothing on this box would notice, because every hostname,
// certificate, tunnel route and OIDC redirect URI is a leaf of this one name.
// The controller's feed reader asks the registry (`network.dns.registration`,
// agent/src/service/web/daily/inputs/vendors.rs); the tab leaves the record
// an unanswered read gives, which its fill replaces.

/** What the tab leaves for the controller's fill. */
export const unanswered = (): Registration => ({
  registrar: null,
  registrarUrl: null,
  expiresIn: null,
  expiresOn: null,
  registeredAgo: null,
  changedAgo: null,
  status: [],
  signed: null,
  nameservers: [],
  note: 'The registry’s RDAP service did not answer.',
})

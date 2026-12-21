import type { BoardInfo } from '../../../lib/dashboard/board-info'
import type { BoardReleases } from '../../../lib/dashboard/board-releases'
import { hostFacts } from '../../../lib/dashboard/host-facts'

// The Motherboard tab: the board from the host snapshot (SMBIOS, read by
// the snapshot script as root) and the firmware beside it. The maker's
// release list is the controller's (`system.board.feeds`): its feed reader
// fills it (agent daily/inputs/releases.rs `BOARD`) from the board's own
// fields, and the app leaves it as a board with no maker gives.

export type BoardData = BoardInfo

const PENDING: BoardReleases = {
  make: null,
  source: null,
  releases: [],
  running: null,
  behind: null,
  checkedAt: null,
  note: null,
  error: null,
}

export async function loadBoard(): Promise<BoardData> {
  const facts = await hostFacts()
  const board = facts.hardware.board
  return {
    vendor: board.vendor,
    model: board.model,
    revision: board.version,
    form: null,
    bios: board.bios,
    releases: PENDING,
  }
}

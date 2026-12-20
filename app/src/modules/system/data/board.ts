import { controllerInput } from '../../../core/bridge'
import type { BoardInfo } from '../../../lib/dashboard/board-info'
import { type BoardReleases, boardReleases } from '../../../lib/dashboard/board-releases'
import { hostFacts } from '../../../lib/dashboard/host-facts'

// The Motherboard tab: the board from the host snapshot (SMBIOS, read by
// the snapshot script as root), the firmware beside it, and MSI's release
// list from its download host — the one vendor feed that answers this box.
// While the controller holds `system.board.feeds` its feed reader fills the
// list (agent daily/inputs/releases.rs `BOARD`) from the board's own fields,
// and the app leaves it as a board with no maker gives.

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
  const releases = controllerInput('system.board.feeds')
    ? PENDING
    : await boardReleases({
        vendor: board.vendor,
        product: board.model,
        biosVersion: board.bios.version,
        biosDate: board.bios.date,
      })
  return {
    vendor: board.vendor,
    model: board.model,
    revision: board.version,
    form: null,
    bios: board.bios,
    releases,
  }
}

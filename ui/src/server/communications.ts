import { controllerOwned } from '../lib/controller-owned'
import type { BridgeReport } from '../modules/communications/data/bridge'
import type { MatrixReport } from '../modules/communications/data/matrix'
import { readFn } from './fn'

// The Communications page's live values, re-read while the page is open: Proton
// Mail Bridge's status file and the Matrix stack helper's. The controller
// answers both (`communications.bridge_report`, `communications.matrix_report`,
// agent/src/service/web/operations.rs); 6.1.6 removed the app's handlers.

export const fetchBridgeReportFn = readFn.handler(
  async (): Promise<BridgeReport> => controllerOwned('communications.bridge_report'),
)

export const fetchMatrixReportFn = readFn.handler(
  async (): Promise<MatrixReport> => controllerOwned('communications.matrix_report'),
)

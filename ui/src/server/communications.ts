// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  BridgeReport,
  MatrixReport,
} from '../lib/operation-types'

export const fetchBridgeReportFn = operation<
  undefined,
  BridgeReport
>('communications.bridge_report', 'R')

export const fetchMatrixReportFn = operation<
  undefined,
  MatrixReport
>('communications.matrix_report', 'R')

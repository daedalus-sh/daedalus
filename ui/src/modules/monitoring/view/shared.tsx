import type { LogNeighbour } from '../../../components/logs'

// The log neighbours of the scrape exporters (Metrics only).

/**
 * The two things that produce most of what prometheus stores.
 *
 * Neither has a page anywhere and neither ever will — they are exporters, not
 * services anybody opens — but both are exactly the "you would come looking
 * here when the panel above went wrong" case that `LogNeighbour` is for: much
 * of the System category is drawn from them.
 */
export const SCRAPE_NEIGHBOURS: readonly LogNeighbour[] = [
  {
    source: { container: 'node-exporter' },
    label: 'Your home’s figures',
    role: 'node-exporter: processor, memory, disks, network',
    note: 'Everything the Computers › Overview and System pages draw: CPU, memory, filesystems, the NIC counters and the pressure stall figures. It runs on --network=host because it reads the real /proc, /sys and interfaces, which is also why it is the one target here published on a port rather than dialled over a bridge.',
  },
  {
    source: { unit: 'host-liveness-exporter.service' },
    label: 'Each container’s figures',
    role: 'host-liveness-exporter: also asks if the internet answers',
    note: 'A timer, not a daemon: every 60s it walks the rootless cgroup tree that no packaged exporter can see (container CPU, memory, PIDs and OOM kills for all ~75 containers), pings the gateway and the internet for the Network › General dot, and writes a textfile for node-exporter to pick up. A metric here that stops moving is this not having run, and it looks identical to a container that is idle.',
  },
]

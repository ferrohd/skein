# ADR-107 Events on the simulator's testbed: link events in the medium at their time, strengths, the cut, power events in S2.09b **[Amended by ADR-108: item 1, power events played; ADR-124: item 5, a late event's links; ADR-204: item 5, what a gray link does (S2.14f)]**

- **Status:** Accepted
- **Date:** 2026-12-22
- **Amends / supersedes:** ADR-092 items 1, 3 and 6 (the strengths; link events and jammers on `mesh5` need `ground`
  nodes; S2.09 split); ADR-101 (the budget with events); ADR-105 item 3 (a cut value for link events); 08 §2.3, §2.4,
  §4; 12 §5 (S2.09 split into S2.09a and S2.09b, S2.14)
- **Issue / PR:** #35 (S2.09a)

## Decision
Owner decisions while planning S2.09.
1. **S2.09 is split** (AGENTS.md: more than a day of work):
   - **S2.09a:** the event loop and its log; `link_cut`, `link_restore`, `link_degrade`, `jam_band` with their
     strengths; `eud_attach`, `eud_detach`; `radar`; the uplink events as placeholders.
   - **S2.09b:** `node_down`, `node_up`, `crash`, `reboot`. Until then `skein-sim run` refuses a scenario with any of
     them before it touches simhost; `skein-sim check` reads and checks them as before.
2. **`link_degrade` takes `attenuation_db`,** required and above 0 dB: that much more loss on the path, in both
   directions. The link still follows the nodes. A link already degraded takes the new attenuation in place of the
   old.
3. **`jam_band` takes `interference_dbm`,** required and finite: the jammer's power at the node's receiver, over the
   20 MHz of the SNR (ADR-087). It adds to the noise as powers add:
   SINR = received − 10·log10(10^(−91/10) + 10^(I/10)). A jammer at −91 dBm costs 3.0 dB, at −81 dBm 10.4 dB, at
   −71 dBm 20.0 dB.
   - **One way:** the links into the node on the band, and only those; the node's own transmissions keep their SNR.
     wmediumd has no carrier sense to model a jammer that keeps the node from sending.
   - **RSSI:** wmediumd reports a frame's signal as its link's SNR + −91 dBm, so a jammer lowers the RSSI too, which a
     real radio's would not show.
4. **A cut is an SNR of −10 dB,** in both directions until `link_restore`. The pinned fork loses every frame at an SNR
   of 0 dB or less (`get_error_prob_from_snr`, `per.c`) and drops group-addressed frames under −90 dBm
   (`CCA_THRESHOLD`: an SNR under 1 dB). −10 dB is 10 dB below that edge, so the cut holds if per-frame fading is
   enabled later. It is the value of ADR-100 and of the VM test `wmediumd`, which no frame crossed.
5. **What link events do is a function of the timeline and the time** (`link::Impairments`), part of the link plan
   (ADR-105):
   - **At their own time:** the links an event changes are set when it happens, not at the next 10-Hz tick; a jammer's
     end is a time of its own. Events at one time take effect together.
   - **At t = 0:** events at 0 s are already in the links set before the containers boot.
   - **`skein-sim check --links --at`** shows the SNR the testbed sets then: cut, or the budget with its attenuation
     and its jammer.
   - **Precedence:** a link on another channel has none; a cut link is cut; otherwise its budget, with its
     attenuation and the jammer at its receiver, both if both apply.
6. **The other events act on the testbed at their time:**
   - **`eud_attach`, `eud_detach`:** the EUD's end of its link (`eth0` in `skein-<N>-eud`) up or down, so the node's
     EUD port gets or loses its carrier, as at the start (ADR-093).
   - **`radar`:** a write to the node's `mesh5` radio's `dfs_simulate_radar` in hwsim's debugfs
     (`/sys/kernel/debug/ieee80211/skein-<N>-mesh5/hwsim/`), which reports radar on the channel the radio operates on.
   - **Uplink events:** logged as placeholders until S6.01 gives the gateways a WAN.
7. **Each event is logged in skein-sim's journal once done:** the run's time (`t_s`), how late it came (`late_ms`),
   its kind and its text, and the number of directions it set for link events. A jammer's end has a line of its own.
   An event that fails ends the run with an error after the testbed is removed (`RunError::Play`), as a failed link
   update does since ADR-105. A file of the run's events comes with the run's outputs (S2.11, S2.13).
8. **Link events and jammers on `mesh5` need `ground` nodes,** as radar does (05): a scenario that names `mesh5` at a
   node without it is refused at load, at the event. Without `band`, a link event acts on the bands its nodes run.

## Why
- **A relative attenuation:** a degraded link stays a link between moving nodes, as an obstacle or a body would make
  it. A fixed SNR would ignore the movement, and could raise a weak link.
- **The jammer's power:** what a jammer near a receiver is, in the units of the budget; its cost in SNR follows. A
  noise rise in dB is that cost, not the jammer.
- **Events at their time:** reroute measurements (T3, T12) take the event's time as the moment of the cut; a 100-ms
  tick would blur it.
- **A function of time:** the testbed and `check` give the same SNRs, and the links at a time do not depend on the
  order the loop saw the events in.
- **Failures end the run:** a run whose events did not happen is not the scenario.
- **The split:** the power events need the most design (what a node that is off looks like in wmediumd, which fakes
  ACKs for a radio that is gone; the container template's `Restart=on-failure`; a radio's DFS state across a reboot),
  and the rest does not depend on it.

## Rejected alternatives
- **`snr_db` for a degradation,** or both keys: see Why.
- **`noise_rise_db` for a jammer:** see Why.
- **A cut at 0 dB:** on the model's edge.
- **Link events at the next tick:** up to 100 ms late.
- **A per-run event file now:** there is no run output directory before S2.11 and S2.13.
- **All of S2.09 in one PR:** more than a day of work.

## Consequences
- **Code:**
  - `scenario`: `Attenuation`; `LinkChange::Degrade(Attenuation)`; `Action::Jam`'s `interference`; the `mesh5` check.
  - `link`: the budget's `Impairment`, `Impairments`, `CUT_SNR`, `Outcome::Cut`; the link plan holds the timeline.
  - `testbed`: `events::play` in place of `air::follow`; `Links::set_state`; the `Radar` port with hwsim's debugfs;
    `RunError::NotYet` and `RunError::Play`.
- **Tests:**
  - **Unit:** the strengths and the `mesh5` check; the budget with attenuation and interference by hand; the events in
    force at each time, direction by direction; the play on a paused clock (events at their own time off the tick
    grid, a jammer's end, EUD and radar calls, failures); a run's events after the boot, a cut at 0 s before it.
  - **Integration:** `check --links --at` with events; a run with power events refused before the run lock.
  - **VM `sim-events`:** each kind but the power events, by what it does: station signals for a degradation and a
    jammer, the EUD port's carrier, ping across a cut and after its restore, wpa_supplicant's `DFS-RADAR-DETECTED`,
    the placeholders in the journal.
- **Docs:** 08 §2.3, §2.4, §4; 07 §6.3; 12 (S2.09a, S2.09b, S2.14); ADR-092, ADR-101 and ADR-105 marked.

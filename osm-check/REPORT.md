Status: incomplete (no data fetched: the sandbox network policy blocks all four OSM hosts)

## Summary
- Nothing could be downloaded. No findings yet for either circuit.
- Cause: the cloud sandbox's proxy refuses overpass-api.de, overpass.private.coffee, maps.mail.ru and api.openstreetmap.org (HTTP 403).
- This is a permissions problem, not busy servers. Later runs will fail the same way unless the environment's network policy allows these hosts.
- Next: allow those hosts in the environment's network settings (or run the check from a machine with open internet).

## Spa-Francorchamps
Not checked: no data (hosts blocked).

## Red Bull Ring
Not checked: no data (hosts blocked).

## Attempts
Run 1 (2026-12-17 ~02:00 UTC): all 4 sources failed with proxy 403. See attempts.md.

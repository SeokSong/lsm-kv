# Attempts

## Run 1 (about 02:00 UTC, 2026-12-17)

Problem type: the network is BLOCKED by this sandbox's policy. It is not a busy-server problem.
Every host was refused by the agent proxy with HTTP 403 ("this session's network settings don't allow this host"). No request reached OSM.

Requests (all Spa-Francorchamps; Red Bull Ring not tried, since the same hosts are blocked and the rule is to avoid wasted requests):

| Time (UTC) | Endpoint | Result | Bytes | Seconds |
|---|---|---|---|---|
| 02:00:41 | https://overpass-api.de/api/interpreter | proxy CONNECT 403 | 0 | 0.35 |
| 02:00:45 | https://overpass.private.coffee/api/interpreter | proxy CONNECT 403 | 0 | 0.27 |
| 02:00:45 | https://maps.mail.ru/osm/tools/overpass/api/interpreter | proxy CONNECT 403 | 0 | 0.27 |
| 02:00:45 | https://api.openstreetmap.org/api/0.6/map?bbox=5.955,50.425,5.995,50.450 | proxy CONNECT 403 | 0 | 0.27 |

No retries: a 403 from the proxy is a policy block, not "at capacity". Retrying cannot help.

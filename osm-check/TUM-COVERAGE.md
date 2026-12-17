# TUM racetrack-database coverage (checked 2026-12-17)

Source: README of https://github.com/TUMFTM/racetrack-database (LGPL-3.0). 25 tracks. I downloaded all 25 files and measured each lap length (sum of segments).
How TUM made it: centerline from OpenStreetMap GPS points, smoothed. Widths read from satellite images by an image-processing program. Quality varies by location (their words).

| TUM file | Lap m (measured) | Mean width m | Note |
|---|---|---|---|
| Austin | 5508 | 13.9 | F1 |
| BrandsHatch | 3905 | 9.2 | DTM; probably GP layout (not checked) |
| Budapest | 4377 | 10.0 | F1 |
| Catalunya | 4650 | 11.2 | F1; layout version not checked |
| Hockenheim | 4569 | 12.6 | F1 / DTM |
| IMS | 4022 | 15.3 | IndyCar, road-course length (not checked) |
| Melbourne | 5299 | 12.3 | F1; official length was about 5303 m before the 2022 change and 5278 m after, so likely the OLD layout (from memory, not verified) |
| MexicoCity | 4297 | 12.2 | F1 |
| Montreal | 4358 | 9.7 | F1 |
| Monza | 5790 | 9.4 | F1 |
| MoscowRaceway | 4063 | 11.7 | DTM |
| Norisring | 2296 | 15.9 | DTM |
| Nuerburgring | 5144 | 11.8 | GP circuit |
| Oschersleben | 3692 | 10.6 | DTM |
| Sakhir | 5406 | 13.4 | GP layout |
| SaoPaulo | 4305 | 11.9 | F1 |
| Sepang | 5537 | 14.6 | F1 |
| Shanghai | 5445 | 13.0 | F1 |
| Silverstone | 5887 | 13.8 | F1 |
| Sochi | 5841 | 12.6 | F1 (no longer on the calendar) |
| Spa | 7000 | 9.8 | F1 |
| Spielberg | 4315 | 11.0 | F1 |
| Suzuka | 5803 | 9.8 | F1 |
| YasMarina | 5547 | 12.9 | F1; official length is 5281 m since the 2021 rebuild, so this is the OLD layout (from memory, not verified) |
| Zandvoort | 4316 | 10.5 | DTM; F1 layout is about 4259 m, so layout version not checked |

## F1 2026 calendar vs TUM
The calendar has 24 rounds in most sources. One ESPN headline says Bahrain and Saudi were cancelled (22 rounds). I could not open the article. The circuit list below is from the race names and venues in search results plus my own knowledge. The official FIA page could not be opened (host blocked), so treat it as unverified.

| Covered by TUM (16) | NOT in TUM (8) |
|---|---|
| Melbourne*, Shanghai, Suzuka, Sakhir, Montreal, Catalunya, Spielberg, Silverstone, Spa, Budapest, Zandvoort, Monza, Austin, Mexico City, Interlagos, Yas Marina* | Jeddah, Miami, Monaco, Madrid (new in 2026), Baku, Singapore, Las Vegas, Lusail (Qatar) |

\* layout may be outdated (see table).

## iRacing and the series you care about
NOT DONE properly. iracing.com and the track-list sites I found (coachdaveacademy.com, traxion.gg) are blocked in this sandbox, and the search results did not contain a full list. Per-series track lists for F1, F2, F3, GT3, GT2 and LMDh/LMP2 were not found. I did not verify that iRacing has an F2 car at all.
Without the list, the safe statement is: TUM covers 25 tracks and iRacing has well over 100 track configurations, so many will be missing. Well-known road circuits that are NOT in TUM include (from memory, unverified against iRacing): Daytona road course, Sebring, Road America, Watkins Glen, Laguna Seca, Lime Rock, Virginia International, Mid-Ohio, Road Atlanta, Sonoma, Long Beach, Imola, Le Mans, Paul Ricard, Fuji, Okayama, Bathurst, Phillip Island, Oulton Park, Donington, Mugello, Algarve, Misano, Kyalami, Monaco, Baku, Jeddah, Miami, Las Vegas, Lusail, Singapore.
To finish this: allow iracing.com (or provide the iRacing track list export / data API `track/get` output), plus the series season schedules.

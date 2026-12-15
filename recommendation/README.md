# Offline recommendation fixture

Use Python 3.10+ from the repository root in PowerShell 7. No packages or servers are required.

```powershell
py -3 recommendation/engine.py import
py -3 recommendation/engine.py coverage
'{"version":1,"text":"eighties duet"}' | py -3 recommendation/engine.py query
'{"version":1,"composer":"Ilayaraja","singers":["SPB","Janaki"],"years":[1980,1989]}' | py -3 recommendation/engine.py query
'{"version":1,"mode":"similar","seed":"a","exclude":["e"]}' | py -3 recommendation/engine.py query
'{"version":1,"mode":"rediscover"}' | py -3 recommendation/engine.py query
'{"version":1,"mode":"mix","seconds":420}' | py -3 recommendation/engine.py query
py -3 -m unittest discover -s recommendation
```

## Fixture contract v1

Import accepts an optional local JSON path and replaces the single raw snapshot in fixture.sqlite3. Use --db to select a separate local fixture database. See fixture.json for synthetic data. Library, generation, revision and as_of identify the snapshot. Each track has a unique string id, a recording group and a title. Optional fields include album, original film, original year, release_year, language, seconds, composer, individual singers and days_since_play relative to as_of. Null means unknown. Use consistent listening evidence across editions.

Coverage counts editions per decade. Release year supplies the decade when original year is missing. Only original years count toward year coverage. Edit aliases.json to resolve credits by role. Resolutions appear separately with their source and match criterion. Unknown or conflicting names go to review. No tags are inferred or written.

## Query contract v1

Pass one JSON object by argument or UTF-8 stdin. Mode defaults to search. Text accepts an exact title, “eighties duet” or a decade such as “1980s duets”. Structured queries accept exact title, film, composer, all required singers, inclusive years and duet=true for exactly two distinct fully resolved singers. Seed and exclude use track IDs and remove whole recording groups.

Similar requires a seed and scores two points per shared singer, two for composer and one for decade. Rediscover orders known listens by age. Mix requires a positive seconds budget and greedily takes fitting tracks in rank order, breaking ties by ID. It can underfill. Unknown durations are excluded from timed queries.

Responses echo snapshot identity and interpretation, with ordered results, reasons and known_seconds. An empty list preserves strict filters. Invalid requests exit with code 2. This prototype has no live history, voice, network or queue access.

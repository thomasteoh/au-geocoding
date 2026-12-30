# Where landmark facts come from

OpenStreetMap is the base and is refreshed weekly. The rest was gathered once, on 29 December 2026, by `scripts/enrich.py`. Its output, `enrich.tsv`, is laid over the map at each refresh. It is data, so it is not in the repository. Backups include it, and `geoau hydrate --extra` loads it. Nothing updates it, so it ages from the dates below.

"Published" is what the publisher's page or file says. "Records as of" is how old the facts are, which can be much older.

| Source | Licence | Published | Records as of | Used for |
|---|---|---|---|---|
| [School Locations 2026](https://discover.data.vic.gov.au/dataset/school-locations-2026), Victorian Department of Education | CC BY 4.0 | File 18 October 2026, page 19 October 2026 | 2026 | Addresses, missing schools |
| [NSW public schools master dataset](https://data.nsw.gov.au/data/dataset/nsw-education-nsw-public-schools-master-dataset), NSW Department of Education | CC BY 4.0, except the ICSEA columns, which are not used | File 2 October 2026, page 9 November 2026 | 2 October 2026 | Addresses, missing schools |
| [Aged Care Homes and Branches](https://www.arcgis.com/home/item.html?id=6bd9896c32ea46039f4e403430106dbe), Department of Health, Disability and Ageing, based on Australian Institute of Health and Welfare material | CC BY 4.0 | June 2026, loaded 3 December 2026 | June 2026 | Addresses, missing homes, marking mapped places as aged care homes |
| [Overture Maps places](https://docs.overturemaps.org/guides/places/), release 2026-12-16.0 | CDLA Permissive 2.0 and CC0 | 16 December 2026 | Mostly December 2026, some older | Addresses, missing businesses |
| [Liquor licence premises list](https://data.nsw.gov.au/data/dataset/liquor-licence-premises-list), Liquor & Gaming NSW | CC BY | 18 June 2024 | 7 June 2024 | Addresses only |
| Emergency Management Facilities, Geoscience Australia | CC BY 4.0 | Between about September 2025 and September 2026, by layer | Almost all 2018, some 2014 to 2016 | Addresses only |
| Liquid Fuel Facilities, Geoscience Australia | CC BY 4.0 | About February 2026 | 2011 to 2022, a third undated | Addresses only |

The last three are too old to say a place still exists, so they only add addresses to places already on the map.

## Rules

- An address is kept only if it matches a current G-NAF address close to the place, by number and street.
- The map's own address wins, then the sources in the order above.
- Overture places are added only when it is at least 95% sure they exist and the record is from 2025 or later.
- Overture's Foursquare records are left out. They are under Apache 2.0, which OpenStreetMap's [list of compatible licences](https://osmfoundation.org/wiki/Licence/Licence_Compatibility) doesn't mention.

## Looked at and not used

| Source | Why |
|---|---|
| ACARA national school list | Terms don't allow passing it on |
| ACECQA childcare list | Rights reserved |
| WA schools | Non-commercial use only |
| Landgate, NSW Spatial Services | Custom or unstated licence |
| National public toilet map | Couldn't read its licence |
| Victorian liquor licences | Download links are broken |
| Victorian courts, ACT schools | From 2014 and 2017 |
| Geoscience Australia railway stations, WA fire and emergency stations | No addresses |
| Queensland, SA and data.gov.au portals | Blocked or failed when tried, so not assessed |

## Past releases

`past.db` holds changes only, made once from these on 30 December 2026.

| Source | Used for | Published | Licence |
|---|---|---|---|
| [gnaf-loader copies of G-NAF](https://github.com/minus34/gnaf-loader) | Address changes, May 2021 to November 2026 | Quarterly. November 2022 has no copy in a usable form, so August 2022 is compared with February 2023 | G-NAF end user licence agreement |
| [Geofabrik's map of Australia](https://download.geofabrik.de/australia-oceania/) | Landmark changes, 2014 to 2026 | Each 1 January, and 27 and 28 December 2026 | ODbL 1.0 |

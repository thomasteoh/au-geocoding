# Data and licence

## Addresses

Addresses are sourced from G-NAF, the national address file published quarterly by Geoscape Australia from state, territory and Commonwealth records. This server contains {{count}} addresses from {{release}}.

Results may be stored, combined with other data, displayed on any map and used commercially, subject to two conditions.

1. Attribution is required. Suitable wording appears in the footer of this site. The [licence agreement](https://data.gov.au/data/dataset/geocoded-national-address-file-g-naf/resource/09f74802-08b1-4214-a6ea-3591b2753d30) is authoritative.
2. Addresses must not be used to send mail unless each one is verified against another source. See the [fact sheet](https://data.gov.au/data/dataset/19432f89-dc3a-4ef3-b943-5326ef1dbecc/resource/9a8f6baa-f790-49a0-84b1-3cb39a6a1b88/download/fact-sheet-open-g-naf-use-restriction.pdf).

## Landmarks

Landmarks and businesses are sourced from [OpenStreetMap](https://www.openstreetmap.org/copyright) under the Open Database Licence. Attribution to "OpenStreetMap contributors" is required wherever they are displayed. A published database derived from them must be shared under the same terms. `places=false` excludes them from results.

Street addresses for landmarks, and some additional places, come from the sources below. They were loaded once in December 2026 and adapted to match G-NAF. Attribution is required for each source used.

| Source | Licence | Published |
|---|---|---|
| [School Locations 2026](https://discover.data.vic.gov.au/dataset/school-locations-2026), State of Victoria (Department of Education) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | October 2026 |
| [NSW public schools master dataset](https://data.nsw.gov.au/data/dataset/nsw-education-nsw-public-schools-master-dataset), State of New South Wales (Department of Education) | CC BY 4.0 | October 2026 |
| [Aged Care Homes and Branches](https://www.arcgis.com/home/item.html?id=6bd9896c32ea46039f4e403430106dbe), Department of Health, Disability and Ageing, based on Australian Institute of Health and Welfare material | CC BY 4.0 | June 2026 |
| [Overture Maps](https://docs.overturemaps.org/guides/places/) places | [CDLA Permissive 2.0](https://cdla.dev/permissive-2-0/) and CC0 | 16 December 2026 |
| [Liquor licence premises list](https://data.nsw.gov.au/data/dataset/liquor-licence-premises-list), Liquor & Gaming NSW | CC BY | June 2024 |
| Emergency Management Facilities, Commonwealth of Australia (Geoscience Australia) | CC BY 4.0 | 2025 to 2026, records mostly from 2018 |
| Liquid Fuel Facilities, Commonwealth of Australia (Geoscience Australia) | CC BY 4.0 | 2026, records from 2011 to 2022 |

## Limitations

- About 120,000 streets have no recorded addresses. They are returned with a note, at the point G-NAF supplies.
- Lot numbers can repeat within a street. `notes` states how many addresses share the lot, and confidence is at most `medium`.
- New developments can take one or two releases to appear.
- PO boxes and delivery point ids are not included.
- Norfolk, Christmas and Cocos (Keeling) Islands are included under the state `OT`.

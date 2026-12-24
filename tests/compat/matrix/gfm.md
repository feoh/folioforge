---
title: Tidepool survey handbook
author: Mara Quill
date: 2024-05-11
references:
- id: quill2023
  type: article-journal
  author:
  - family: Quill
    given: Mara
  title: Limpet counts at Gannet Cove
  container-title: Shore Notes
  issued: 2023
---

# Survey day

Low water exposes *three* pools, **two** ledges and one ~~sandbar~~ gully; see
[the club site](https://example.org/tides "Tide club") or https://example.org/map.
Type `count --all` at the desk.[^kit]

[^kit]: The kit lives in the *blue* shed.

## Before you leave

- Check the tide table
  - low water at 06:40
  - low water at 19:05
    - carry a lamp
- Pack the quadrat

- [x] Book the boat
- [ ] Charge the radios

1. Walk to the marker post
2. Lay the quadrat
   1. Photograph it
   2. Count the limpets
3. Rinse the kit

## Results

| Pool  | Limpets | Notes     |
|:------|--------:|:---------:|
| North |      14 | shaded    |
| South |       9 | *exposed* |

![A limpet on wet rock](limpet.png "Limpet")

> Leave every stone as you found it.
>
> > Even the small ones.

```python
def density(count, area):
    return count / area  # limpets per m²
```

---

> [!WARNING]
> Watch for swell after storms. :ocean:

The density is $d = n / a$.

<details><summary>Afterwards</summary>Fish and chips.</details>

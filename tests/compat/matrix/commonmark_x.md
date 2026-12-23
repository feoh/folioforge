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

# Survey day {#survey-day .chapter}

Low water exposes *three* pools, **two** ledges and one ~~sandbar~~ "gully"; see
[the club site](https://example.org/tides "Tide club") or [Results].
Write H~2~O and m^2^ by hand; type `count --all`{.sh} at the desk.[^kit]

[^kit]: The kit lives in the *blue* shed.

## Before you leave

- Check the tide table
  - low water at 06:40
    - carry a lamp
- Pack the quadrat

a) Walk to the marker post
b) Lay the quadrat
   1. Photograph it
   2. Count the limpets

- [x] Book the boat
- [ ] Charge the radios

Quadrat
: A square frame, 0.5 m a side.

## Results

| Pool  | Limpets | Notes     |
|:------|--------:|:---------:|
| North |      14 | shaded    |
| South |       9 | *exposed* |

![A limpet on wet rock](limpet.png "Limpet"){width=40%}

> Leave every stone as you found it.

```python
def density(count, area):
    return count / area  # limpets per m²
```

::: {.warning #swell}
Watch for [swell]{.term} after storms. :ocean:
:::

The density is $d = n / a$, so

$$d = 14 / 0.25$$

***

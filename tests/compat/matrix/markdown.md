---
title: Tidepool survey handbook
subtitle: Notes for new volunteers
author:
- Mara Quill
- Ines Oduya
date: 2024-05-11
lang: en-GB
keywords: [limpets, tides]
abstract: |
  How we count *limpets* at Gannet Cove.
---

# Survey day {#survey-day .chapter}

Low water exposes *three* pools, **two** ledges and one ~~sandbar~~ "gully" --- see
[the club site](https://example.org/tides "Tide club") or <https://example.org/map>.
Write H~2~O and m^2^ by hand; type `count --all` at the desk.[^kit] Read [Before you leave].

[^kit]: The kit lives in the *blue* shed.

    Return it dry.

## Before you leave

- Check the tide table
    - low water at 06:40
    - low water at 19:05
        - carry a lamp for the evening visit
- Pack the quadrat

1. Walk to the marker post
2. Lay the quadrat
    1. Photograph it
    2. Count the limpets
3. Rinse the kit

Quadrat
:   A square frame, 0.5 m a side.

Splash zone
:   Rock wetted by spray only.
:   Home of periwinkles.

## Results

  Pool     Limpets   Notes
  ------- --------- ----------
  North          14  shaded
  South           9  *exposed*

  : Counts for May

| Ledge | Depth (cm) |
|:------|-----------:|
| Upper |         12 |
| Lower |         30 |

![A limpet on wet rock](limpet.png){#fig-limpet width=40%}

The density is $d = n / a$, so

$$d = \frac{14}{0.25} = 56$$

> Leave every stone as you found it.
>
> > Even the small ones.

```python
def density(count, area):
    return count / area  # limpets per m²
```

::: {.warning #swell}
Watch for [swell]{.term} after storms.
:::

| Gannet Cove
|    North path

* * *

Earlier counts agree [@quill2019, p. 4; @oduya2021].

# DocBook reader oracle fixtures

`unnamespaced-v4.xml` and `namespaced-v5.xml` are locally authored inputs. Their expected JSON was captured before selecting dependencies with `/tmp/folioforge-pandoc-3.14/bin/pandoc -f docbook -t json <fixture>` using Pandoc 3.14. The `docbook4-format.stderr` and `docbook5-format.stderr` files record the attempted `-f docbook4` / `-f docbook5` invocations, both of which report `Unknown input format`; consequently only the functional `docbook` name is registered.

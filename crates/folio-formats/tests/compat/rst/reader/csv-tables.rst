Tables with separated values
============================

.. csv-table:: Tides of *May*
   :header: "Port", "High, *metres*"
   :widths: 10, 30

   Quay, 4.2
   "Old ""Pier""", "- one
   - two"
   Short

.. csv-table::
   :header-rows: 1
   :delim: ;
   :quote: %
   :escape: \

   a;%b;c%
   1;%2\%%

.. csv-table::

   simple,"two
   lines"
   3,`link <https://e.org/>`_

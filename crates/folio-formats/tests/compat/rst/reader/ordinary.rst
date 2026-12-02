==========
Tidewater
==========

-----------------------------------------------
A small tide-table service for harbour masters
-----------------------------------------------

:Author: Morgan Reyes; Sam Okafor
:Version: 0.4.2
:Date: 2026-03-14
:License: MIT

.. contents:: On this page
   :local:

Overview
========

Tidewater publishes predicted high and low water times for a list of
harbours as JSON and as printable tables. It reads harmonic constants
from the national survey [#survey]_ and caches the results for a week.

.. note:: Predictions are not a substitute for official notices to
   mariners. Always check the `harbour authority`_ before sailing.

Installation
============

Tidewater needs Python 3.11 or newer::

   python -m pip install tidewater

To work on the code itself, clone the repository and install the
development extras:

.. code-block:: console

   git clone https://git.example.org/tidewater.git
   cd tidewater
   python -m pip install -e '.[dev]'

Configuration
=============

Settings live in ``tidewater.toml``. The most common options are:

=================  =========  ===================================
Option             Default    Meaning
=================  =========  ===================================
``cache_days``     ``7``      How long predictions are kept.
``timezone``       ``UTC``    Zone used for printed tables.
``harbours``       (none)     Harbour identifiers to publish.
=================  =========  ===================================

Each harbour entry may override the datum:

.. code-block:: toml
   :caption: tidewater.toml

   [harbours.port-isaac]
   datum = "chart"

Usage
=====

1. Fetch the constants with ``tidewater fetch``.
2. Publish the tables:

   .. code-block:: console

      tidewater publish --format json

3. Serve the output directory with any static web server.

The command line accepts these flags:

-v, --verbose   Print progress for each harbour.
--dry-run       Compute predictions without writing files.

Known limitations
-----------------

- Harbours with strong river flow (for example the |estuary|) are less
  accurate.
- Times are rounded to the nearest minute.

See `Configuration`_ for timezone handling and the changelog__ for
release history.

__ https://git.example.org/tidewater/CHANGES.rst

Contributing
============

Bug reports and patches are welcome; read CONTRIBUTING.rst first and
run the tests with ``pytest -q``. Questions go to
maintainers@tidewater.example.

.. |estuary| replace:: Severn *estuary*
.. _harbour authority: https://harbours.example.gov/notices
.. [#survey] Harmonic constants are refreshed every January.

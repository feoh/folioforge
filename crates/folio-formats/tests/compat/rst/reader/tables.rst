Simple tables
=============

=========  ========  ==========
Option     Default   Meaning
=========  ========  ==========
``-v``     off       Verbose
                     output.
``-q``     on        Quiet mode
---------  --------  ----------
``-n N``   4         Worker count
=========  ========  ==========

=====  ======
north  cold
south  warm
=====  ======

Grid tables
===========

+-------------+------------------+
| Feature     | Notes            |
+=============+==================+
| Spans       | A cell may span  |
|             | several lines.   |
+-------------+------------------+
| Lists       | - first          |
|             | - second         |
+-------------+------------------+
| A cell spanning both columns   |
+--------------------------------+

+------+------+------+
| tall | b    | c    |
|      +------+------+
|      | wide        |
+------+-------------+

Blank rows between simple table rows
=====================================

=====  =====
left   right

lower  pair
=====  =====

=====  =====
left   right

       continuation
=====  =====

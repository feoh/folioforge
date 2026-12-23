Includes
========

A file that is not there:

.. include:: no-such-file.rst

.. include:: rst-included/part.rst

* In an item:

  .. include:: rst-included/lines.txt
     :start-line: 2
     :end-line: -2

.. note::

   .. include:: rst-included/lines.txt
      :start-after: second
      :end-before: fifth

.. include:: rst-included/lines.txt
   :code: python
   :number-lines: 4
   :class: extra
   :name: listing
   :start-after: first

.. include:: no-such-file.txt
   :literal:

.. Include:: rst-included/lines.txt
   :start-line: 90

.. include:: rst-included/lines.txt

   With content this is a comment.

Shown only::

   .. include:: rst-included/part.rst

See `the target`_ [#note]_.

.. [#note] .. include:: rst-included/nested/deep.rst

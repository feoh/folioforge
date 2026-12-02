Substitutions
=============

The |project| tool ships the |logo| logo, a |linked|_ reference, the
|badge| badge and the |marks| marks.
A single-word |word| replacement, an emphasised |emph| one, and a
substitution inside a word: pre\ |word|\ post.
An undefined |missing| reference stays visible.
A substitution defined later inside a list is still found: |late|.

.. |project| replace:: *Folio* forge
.. |logo| image:: logo.png
   :width: 20px
.. |linked| replace:: the forge
.. |badge| image:: badge.svg
   :alt: Build status
   :target: https://ci.example/build
.. |marks| unicode:: 0xA9 U+2122 x2014 .. trailing words
.. |word| replace:: single
.. |emph| replace:: *stressed*

- A list item.

  .. |late| replace:: late value

.. _linked: https://forge.example/

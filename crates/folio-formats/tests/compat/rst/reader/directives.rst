Nested directives
=================

.. note:: Back up the configuration before upgrading.

   .. warning::
      :class: urgent

      Version 2 changes the default port, see ``port`` below.

      .. code-block:: toml
         :number-lines: 10
         :name: port-config

         [server]
         port = 8443

           # indented comment

         timeout = 30

   After the warning, the note continues.

.. admonition:: Release checklist
   :class: checklist

   1. Tag the commit.
   2. Publish the archive.

.. container:: card wide
   :name: summary-card

   .. tip:: Containers may hold other directives.

.. topic:: Topic heading

   Topic body text.

.. sidebar:: Margin note
   :subtitle: optional

   Sidebar body text.

.. image:: images/diagram one.png
   :alt: Architecture diagram
   :width: 300
   :height: 2in
   :scale: 50%
   :align: center
   :target: https://example.org/diagram

.. figure:: images/flow.svg
   :name: flow-figure
   :figclass: wide-figure
   :width: 80%

   The request *flow*.

   A legend paragraph explains the arrows.

.. raw:: html

   <aside>Raw markup</aside>

.. math::

   e^{i\pi} + 1 = 0

   a^2 + b^2 = c^2

.. code:: python

   print("hello")

.. class:: lead

A paragraph with a class.

.. epigraph::

   Simplicity is a prerequisite for reliability.

.. compound::

   The compound paragraph.

.. rubric:: Appendix

.. line-block::

   first line
   second line

.. custom-widget:: argument text
   :colour: blue

   Unknown directives keep their body.

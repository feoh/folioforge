Inline markup
=============

Plain *emphasis*, **strong emphasis**, ``inline literal`` and `default role`.
Roles: :emphasis:`e`, :strong:`s`, :literal:`l`, :code:`c`, :math:`x^2`,
:sup:`2`, :sub:`i`, :title-reference:`T`, :RFC:`2119`, :PEP:`8`, :abbr:`HTML`
and the suffix form `suffix`:sub:.
Escapes: \*not emphasis\*, back\\slash and joined\ text.
Markup needs a boundary: x*y*, 2*3*4, (*paren*), "*quoted*" and a.*b*.
Adjacent *a**b* emphasis, **strong *not nested***, *a* *b*.
Literals ``spanning
two lines`` and ``with `ticks` inside``.
Bare links https://example.org/path_(x)., mail@example.org and
<https://angle.example/>.
Interpreted text ending at a word boundary `x`y` stays text.
Dashes -- and --- stay as typed, as do 'single' and "double" quotes.

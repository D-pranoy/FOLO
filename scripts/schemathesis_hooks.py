"""
schemathesis hooks for the conformance harness (scripts/conformance.py), which
loads this file through SCHEMATHESIS_HOOKS.

HTTP clients remove a path's dot segments, `.` and `..` (RFC 3986, section
5.2.4), so a case with a path parameter of `.` or `..` never reaches the node
as generated: `/zones/./deactivate` goes out as `/zones/deactivate`, a path
that names another resource. Such a case tests the client, not the API, and is
left out. No id is `.` or `..` (docs/specs/config-model.md), and the schemas of
`{id}` and `{item}` say so, but schemathesis still generates them as negative
values there, and in the other path parameters.

The same goes for an empty path parameter: schemathesis joins `/zones//test`
to the base URL as `/zones/test`. It generates none itself, but its stateful
phase links `POST /zones` to `/zones/{id}/test` by the id in the request, which
may be empty (the node gives such a zone a new id). The node's own tests send
such paths as they are (crates/folo-node/tests/api.rs).

They also note each case that is about to be sent in the file the harness
names, so that it can tell a case that got no response from one that was never
sent.
"""

from __future__ import annotations

import os
from collections.abc import Mapping
from typing import Any

import schemathesis

REWRITTEN = frozenset({'', '.', '..'})


def reaches_the_node(path_parameters: Mapping[str, object] | None) -> bool:
    """Whether a URL with these path parameters reaches the node as generated."""
    return all(str(value) not in REWRITTEN for value in (path_parameters or {}).values())


@schemathesis.hook  # type: ignore[reportUnknownMemberType]  # the decorator is partly untyped
def filter_case(context: schemathesis.HookContext, case: schemathesis.Case[Any]) -> bool:
    del context
    return reaches_the_node(case.path_parameters)


@schemathesis.hook  # type: ignore[reportUnknownMemberType]
def before_call(
    context: schemathesis.HookContext, case: schemathesis.Case[Any], kwargs: dict[str, Any]
) -> None:
    del context, kwargs
    if path := os.environ.get('FOLO_CONFORMANCE_SENT'):
        with open(path, 'a', encoding='ascii') as sent:
            sent.write(f'{case.id}\n')

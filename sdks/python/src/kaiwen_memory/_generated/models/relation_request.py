from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="RelationRequest")


@_attrs_define
class RelationRequest:
    """
    Attributes:
        dst (str):
        kind (str):
        src (str): "src KIND dst": for `depends_on`, src needs dst.
        track (None | str | Unset): Dependencies only: `revision` (default, bound to dst's current revision) or
            `identity`.
    """

    dst: str
    kind: str
    src: str
    track: None | str | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        dst = self.dst

        kind = self.kind

        src = self.src

        track: None | str | Unset
        if isinstance(self.track, Unset):
            track = UNSET
        else:
            track = self.track

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "dst": dst,
                "kind": kind,
                "src": src,
            }
        )
        if track is not UNSET:
            field_dict["track"] = track

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        dst = d.pop("dst")

        kind = d.pop("kind")

        src = d.pop("src")

        def _parse_track(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        track = _parse_track(d.pop("track", UNSET))

        relation_request = cls(
            dst=dst,
            kind=kind,
            src=src,
            track=track,
        )

        return relation_request

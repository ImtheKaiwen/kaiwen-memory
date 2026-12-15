from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="RelationDto")


@_attrs_define
class RelationDto:
    """
    Attributes:
        created_at (str):
        created_by (str):
        created_commit_id (str):
        dst (str):
        id (str):
        kind (str): `related_to`, `depends_on`, `derived_from`, `supports`, `contradicts`, `supersedes`.
        src (str): `src KIND dst`: "src depends_on dst" means src needs dst.
        workspace_id (str):
        bound_revision (int | None | Unset): Revision of `dst` a dependency is bound to; null = identity-level.
        removed_at (None | str | Unset):
        removed_by (None | str | Unset):
        removed_commit_id (None | str | Unset):
    """

    created_at: str
    created_by: str
    created_commit_id: str
    dst: str
    id: str
    kind: str
    src: str
    workspace_id: str
    bound_revision: int | None | Unset = UNSET
    removed_at: None | str | Unset = UNSET
    removed_by: None | str | Unset = UNSET
    removed_commit_id: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        created_at = self.created_at

        created_by = self.created_by

        created_commit_id = self.created_commit_id

        dst = self.dst

        id = self.id

        kind = self.kind

        src = self.src

        workspace_id = self.workspace_id

        bound_revision: int | None | Unset
        if isinstance(self.bound_revision, Unset):
            bound_revision = UNSET
        else:
            bound_revision = self.bound_revision

        removed_at: None | str | Unset
        if isinstance(self.removed_at, Unset):
            removed_at = UNSET
        else:
            removed_at = self.removed_at

        removed_by: None | str | Unset
        if isinstance(self.removed_by, Unset):
            removed_by = UNSET
        else:
            removed_by = self.removed_by

        removed_commit_id: None | str | Unset
        if isinstance(self.removed_commit_id, Unset):
            removed_commit_id = UNSET
        else:
            removed_commit_id = self.removed_commit_id

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "created_at": created_at,
                "created_by": created_by,
                "created_commit_id": created_commit_id,
                "dst": dst,
                "id": id,
                "kind": kind,
                "src": src,
                "workspace_id": workspace_id,
            }
        )
        if bound_revision is not UNSET:
            field_dict["bound_revision"] = bound_revision
        if removed_at is not UNSET:
            field_dict["removed_at"] = removed_at
        if removed_by is not UNSET:
            field_dict["removed_by"] = removed_by
        if removed_commit_id is not UNSET:
            field_dict["removed_commit_id"] = removed_commit_id

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        created_at = d.pop("created_at")

        created_by = d.pop("created_by")

        created_commit_id = d.pop("created_commit_id")

        dst = d.pop("dst")

        id = d.pop("id")

        kind = d.pop("kind")

        src = d.pop("src")

        workspace_id = d.pop("workspace_id")

        def _parse_bound_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        bound_revision = _parse_bound_revision(d.pop("bound_revision", UNSET))

        def _parse_removed_at(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        removed_at = _parse_removed_at(d.pop("removed_at", UNSET))

        def _parse_removed_by(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        removed_by = _parse_removed_by(d.pop("removed_by", UNSET))

        def _parse_removed_commit_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        removed_commit_id = _parse_removed_commit_id(d.pop("removed_commit_id", UNSET))

        relation_dto = cls(
            created_at=created_at,
            created_by=created_by,
            created_commit_id=created_commit_id,
            dst=dst,
            id=id,
            kind=kind,
            src=src,
            workspace_id=workspace_id,
            bound_revision=bound_revision,
            removed_at=removed_at,
            removed_by=removed_by,
            removed_commit_id=removed_commit_id,
        )

        relation_dto.additional_properties = d
        return relation_dto

    @property
    def additional_keys(self) -> list[str]:
        return list(self.additional_properties.keys())

    def __getitem__(self, key: str) -> Any:
        return self.additional_properties[key]

    def __setitem__(self, key: str, value: Any) -> None:
        self.additional_properties[key] = value

    def __delitem__(self, key: str) -> None:
        del self.additional_properties[key]

    def __contains__(self, key: str) -> bool:
        return key in self.additional_properties

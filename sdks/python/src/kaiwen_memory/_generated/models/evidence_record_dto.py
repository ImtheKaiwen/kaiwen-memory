from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..models.evidence_kind_dto import EvidenceKindDto
from ..types import UNSET, Unset

T = TypeVar("T", bound="EvidenceRecordDto")


@_attrs_define
class EvidenceRecordDto:
    """
    Attributes:
        author (str):
        commit_id (str):
        created_at (str):
        id (str):
        kind (EvidenceKindDto): The evidence kinds of the registry. Documentation type only: the wire fields stay
            strings; a
            test keeps this list equal to `memory_core::validity::EvidenceKind`.
        memory_id (str):
        reference (str):
        revision (int): The revision this evidence is bound to.
        source_kind (str): Who supplied the reference: `user` or `agent`.
        state (str): `asserted`, `integrity_checked`, `verified`, `user_approved`, `rejected`.
        workspace_id (str):
        digest_sha256 (None | str | Unset):
        note (None | str | Unset):
        state_at (None | str | Unset):
        state_by (None | str | Unset): Who set the state (verifier or approver).
        state_note (None | str | Unset):
    """

    author: str
    commit_id: str
    created_at: str
    id: str
    kind: EvidenceKindDto
    memory_id: str
    reference: str
    revision: int
    source_kind: str
    state: str
    workspace_id: str
    digest_sha256: None | str | Unset = UNSET
    note: None | str | Unset = UNSET
    state_at: None | str | Unset = UNSET
    state_by: None | str | Unset = UNSET
    state_note: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        author = self.author

        commit_id = self.commit_id

        created_at = self.created_at

        id = self.id

        kind = self.kind.value

        memory_id = self.memory_id

        reference = self.reference

        revision = self.revision

        source_kind = self.source_kind

        state = self.state

        workspace_id = self.workspace_id

        digest_sha256: None | str | Unset
        if isinstance(self.digest_sha256, Unset):
            digest_sha256 = UNSET
        else:
            digest_sha256 = self.digest_sha256

        note: None | str | Unset
        if isinstance(self.note, Unset):
            note = UNSET
        else:
            note = self.note

        state_at: None | str | Unset
        if isinstance(self.state_at, Unset):
            state_at = UNSET
        else:
            state_at = self.state_at

        state_by: None | str | Unset
        if isinstance(self.state_by, Unset):
            state_by = UNSET
        else:
            state_by = self.state_by

        state_note: None | str | Unset
        if isinstance(self.state_note, Unset):
            state_note = UNSET
        else:
            state_note = self.state_note

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "author": author,
                "commit_id": commit_id,
                "created_at": created_at,
                "id": id,
                "kind": kind,
                "memory_id": memory_id,
                "reference": reference,
                "revision": revision,
                "source_kind": source_kind,
                "state": state,
                "workspace_id": workspace_id,
            }
        )
        if digest_sha256 is not UNSET:
            field_dict["digest_sha256"] = digest_sha256
        if note is not UNSET:
            field_dict["note"] = note
        if state_at is not UNSET:
            field_dict["state_at"] = state_at
        if state_by is not UNSET:
            field_dict["state_by"] = state_by
        if state_note is not UNSET:
            field_dict["state_note"] = state_note

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        author = d.pop("author")

        commit_id = d.pop("commit_id")

        created_at = d.pop("created_at")

        id = d.pop("id")

        kind = EvidenceKindDto(d.pop("kind"))

        memory_id = d.pop("memory_id")

        reference = d.pop("reference")

        revision = d.pop("revision")

        source_kind = d.pop("source_kind")

        state = d.pop("state")

        workspace_id = d.pop("workspace_id")

        def _parse_digest_sha256(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        digest_sha256 = _parse_digest_sha256(d.pop("digest_sha256", UNSET))

        def _parse_note(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        note = _parse_note(d.pop("note", UNSET))

        def _parse_state_at(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        state_at = _parse_state_at(d.pop("state_at", UNSET))

        def _parse_state_by(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        state_by = _parse_state_by(d.pop("state_by", UNSET))

        def _parse_state_note(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        state_note = _parse_state_note(d.pop("state_note", UNSET))

        evidence_record_dto = cls(
            author=author,
            commit_id=commit_id,
            created_at=created_at,
            id=id,
            kind=kind,
            memory_id=memory_id,
            reference=reference,
            revision=revision,
            source_kind=source_kind,
            state=state,
            workspace_id=workspace_id,
            digest_sha256=digest_sha256,
            note=note,
            state_at=state_at,
            state_by=state_by,
            state_note=state_note,
        )

        evidence_record_dto.additional_properties = d
        return evidence_record_dto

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

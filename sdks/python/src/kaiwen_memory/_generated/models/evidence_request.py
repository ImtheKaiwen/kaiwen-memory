from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..models.evidence_kind_dto import EvidenceKindDto
from ..types import UNSET, Unset

T = TypeVar("T", bound="EvidenceRequest")


@_attrs_define
class EvidenceRequest:
    """
    Attributes:
        kind (EvidenceKindDto): The evidence kinds of the registry. Documentation type only: the wire fields stay
            strings; a
            test keeps this list equal to `memory_core::validity::EvidenceKind`.
        reference (str):
        content (None | str | Unset): Optional bytes (not stored): hashed and compared with the digest; a match records
            the
            evidence as `integrity_checked`, which proves equality of bytes and nothing more.
        digest_sha256 (None | str | Unset):
        note (None | str | Unset):
        revision (int | None | Unset): Revision to bind to (default: current).
    """

    kind: EvidenceKindDto
    reference: str
    content: None | str | Unset = UNSET
    digest_sha256: None | str | Unset = UNSET
    note: None | str | Unset = UNSET
    revision: int | None | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        kind = self.kind.value

        reference = self.reference

        content: None | str | Unset
        if isinstance(self.content, Unset):
            content = UNSET
        else:
            content = self.content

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

        revision: int | None | Unset
        if isinstance(self.revision, Unset):
            revision = UNSET
        else:
            revision = self.revision

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "kind": kind,
                "reference": reference,
            }
        )
        if content is not UNSET:
            field_dict["content"] = content
        if digest_sha256 is not UNSET:
            field_dict["digest_sha256"] = digest_sha256
        if note is not UNSET:
            field_dict["note"] = note
        if revision is not UNSET:
            field_dict["revision"] = revision

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        kind = EvidenceKindDto(d.pop("kind"))

        reference = d.pop("reference")

        def _parse_content(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        content = _parse_content(d.pop("content", UNSET))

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

        def _parse_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        revision = _parse_revision(d.pop("revision", UNSET))

        evidence_request = cls(
            kind=kind,
            reference=reference,
            content=content,
            digest_sha256=digest_sha256,
            note=note,
            revision=revision,
        )

        return evidence_request

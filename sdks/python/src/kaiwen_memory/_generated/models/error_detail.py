from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="ErrorDetail")


@_attrs_define
class ErrorDetail:
    """
    Attributes:
        code (str): Stable machine-readable code. Generic codes: `INVALID_ARGUMENT`, `UNAUTHENTICATED`,
            `FORBIDDEN`, `NOT_FOUND`, `CONFLICT`, `ALREADY_EXISTS`, `IDEMPOTENCY_MISMATCH`, `QUEUE_FULL`,
            `TIMEOUT`, `PAYLOAD_TOO_LARGE`, `INTERNAL`; transport and domain codes (structured refusals
            such as `STALE_PLAN` or `CONSENT_NOT_CURRENT`) are listed with their status and retry rule in
            `contracts/api-catalogue.json`. Clients MUST accept codes they do not know.
        message (str):
        current_revision (int | None | Unset):
        expected_revision (int | None | Unset): Present for `CONFLICT`: the revision the client expected and the current
            one.
        field (None | str | Unset): Present for `INVALID_ARGUMENT`.
        items (list[str] | Unset): Present for structured refusals (`REVERT_CONFLICT`, `SUPPORT_NOT_VALID`,
            `RELATION_CYCLE`):
            the offending objects.
    """

    code: str
    message: str
    current_revision: int | None | Unset = UNSET
    expected_revision: int | None | Unset = UNSET
    field: None | str | Unset = UNSET
    items: list[str] | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        code = self.code

        message = self.message

        current_revision: int | None | Unset
        if isinstance(self.current_revision, Unset):
            current_revision = UNSET
        else:
            current_revision = self.current_revision

        expected_revision: int | None | Unset
        if isinstance(self.expected_revision, Unset):
            expected_revision = UNSET
        else:
            expected_revision = self.expected_revision

        field: None | str | Unset
        if isinstance(self.field, Unset):
            field = UNSET
        else:
            field = self.field

        items: list[str] | Unset = UNSET
        if not isinstance(self.items, Unset):
            items = self.items

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "code": code,
                "message": message,
            }
        )
        if current_revision is not UNSET:
            field_dict["current_revision"] = current_revision
        if expected_revision is not UNSET:
            field_dict["expected_revision"] = expected_revision
        if field is not UNSET:
            field_dict["field"] = field
        if items is not UNSET:
            field_dict["items"] = items

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        code = d.pop("code")

        message = d.pop("message")

        def _parse_current_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        current_revision = _parse_current_revision(d.pop("current_revision", UNSET))

        def _parse_expected_revision(data: object) -> int | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(int | None | Unset, data)

        expected_revision = _parse_expected_revision(d.pop("expected_revision", UNSET))

        def _parse_field(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        field = _parse_field(d.pop("field", UNSET))

        items = cast(list[str], d.pop("items", UNSET))

        error_detail = cls(
            code=code,
            message=message,
            current_revision=current_revision,
            expected_revision=expected_revision,
            field=field,
            items=items,
        )

        error_detail.additional_properties = d
        return error_detail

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

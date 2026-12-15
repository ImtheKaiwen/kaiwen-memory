from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="CaptureReportDto")


@_attrs_define
class CaptureReportDto:
    """
    Attributes:
        accepted (int):
        duplicates (int):
        more (bool):
        offset (int):
        quarantined (int):
        skipped_by_policy (int):
        unread_bytes (int):
        reset (None | str | Unset):
    """

    accepted: int
    duplicates: int
    more: bool
    offset: int
    quarantined: int
    skipped_by_policy: int
    unread_bytes: int
    reset: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        accepted = self.accepted

        duplicates = self.duplicates

        more = self.more

        offset = self.offset

        quarantined = self.quarantined

        skipped_by_policy = self.skipped_by_policy

        unread_bytes = self.unread_bytes

        reset: None | str | Unset
        if isinstance(self.reset, Unset):
            reset = UNSET
        else:
            reset = self.reset

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "accepted": accepted,
                "duplicates": duplicates,
                "more": more,
                "offset": offset,
                "quarantined": quarantined,
                "skipped_by_policy": skipped_by_policy,
                "unread_bytes": unread_bytes,
            }
        )
        if reset is not UNSET:
            field_dict["reset"] = reset

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        accepted = d.pop("accepted")

        duplicates = d.pop("duplicates")

        more = d.pop("more")

        offset = d.pop("offset")

        quarantined = d.pop("quarantined")

        skipped_by_policy = d.pop("skipped_by_policy")

        unread_bytes = d.pop("unread_bytes")

        def _parse_reset(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        reset = _parse_reset(d.pop("reset", UNSET))

        capture_report_dto = cls(
            accepted=accepted,
            duplicates=duplicates,
            more=more,
            offset=offset,
            quarantined=quarantined,
            skipped_by_policy=skipped_by_policy,
            unread_bytes=unread_bytes,
            reset=reset,
        )

        capture_report_dto.additional_properties = d
        return capture_report_dto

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

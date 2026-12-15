from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="RevertMemoryRequest")


@_attrs_define
class RevertMemoryRequest:
    """
    Attributes:
        expected_revision (int): Required: the current revision this request is based on.
        to_revision (int): The revision whose content is restored as a NEW revision.
        confirm (bool | Unset): Re-confirm the restored memory (needs the verify permission). Default: the result is
            unverified.
        impact_token (None | str | Unset):
        message (None | str | Unset):
    """

    expected_revision: int
    to_revision: int
    confirm: bool | Unset = UNSET
    impact_token: None | str | Unset = UNSET
    message: None | str | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        expected_revision = self.expected_revision

        to_revision = self.to_revision

        confirm = self.confirm

        impact_token: None | str | Unset
        if isinstance(self.impact_token, Unset):
            impact_token = UNSET
        else:
            impact_token = self.impact_token

        message: None | str | Unset
        if isinstance(self.message, Unset):
            message = UNSET
        else:
            message = self.message

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "expected_revision": expected_revision,
                "to_revision": to_revision,
            }
        )
        if confirm is not UNSET:
            field_dict["confirm"] = confirm
        if impact_token is not UNSET:
            field_dict["impact_token"] = impact_token
        if message is not UNSET:
            field_dict["message"] = message

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        expected_revision = d.pop("expected_revision")

        to_revision = d.pop("to_revision")

        confirm = d.pop("confirm", UNSET)

        def _parse_impact_token(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        impact_token = _parse_impact_token(d.pop("impact_token", UNSET))

        def _parse_message(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        message = _parse_message(d.pop("message", UNSET))

        revert_memory_request = cls(
            expected_revision=expected_revision,
            to_revision=to_revision,
            confirm=confirm,
            impact_token=impact_token,
            message=message,
        )

        return revert_memory_request

from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="PurgeRequest")


@_attrs_define
class PurgeRequest:
    """
    Attributes:
        confirm (None | str | Unset): The token of the plan being applied. Required unless `dry_run`.
        conversations (list[str] | Unset): Client conversations to block as well, for a session that recorded none.
        dry_run (bool | Unset): Only report what would be redacted, and the token that confirms it.
    """

    confirm: None | str | Unset = UNSET
    conversations: list[str] | Unset = UNSET
    dry_run: bool | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        confirm: None | str | Unset
        if isinstance(self.confirm, Unset):
            confirm = UNSET
        else:
            confirm = self.confirm

        conversations: list[str] | Unset = UNSET
        if not isinstance(self.conversations, Unset):
            conversations = self.conversations

        dry_run = self.dry_run

        field_dict: dict[str, Any] = {}

        field_dict.update({})
        if confirm is not UNSET:
            field_dict["confirm"] = confirm
        if conversations is not UNSET:
            field_dict["conversations"] = conversations
        if dry_run is not UNSET:
            field_dict["dry_run"] = dry_run

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)

        def _parse_confirm(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        confirm = _parse_confirm(d.pop("confirm", UNSET))

        conversations = cast(list[str], d.pop("conversations", UNSET))

        dry_run = d.pop("dry_run", UNSET)

        purge_request = cls(
            confirm=confirm,
            conversations=conversations,
            dry_run=dry_run,
        )

        return purge_request

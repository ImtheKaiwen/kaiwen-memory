from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="RedactRequest")


@_attrs_define
class RedactRequest:
    """
    Attributes:
        checkpoint_ids (list[str] | Unset):
        confirm (None | str | Unset):
        conversations (list[str] | Unset):
        dry_run (bool | Unset):
        event_ids (list[str] | Unset):
        memory_ids (list[str] | Unset):
        session_id (None | str | Unset):
        tags (list[str] | Unset):
    """

    checkpoint_ids: list[str] | Unset = UNSET
    confirm: None | str | Unset = UNSET
    conversations: list[str] | Unset = UNSET
    dry_run: bool | Unset = UNSET
    event_ids: list[str] | Unset = UNSET
    memory_ids: list[str] | Unset = UNSET
    session_id: None | str | Unset = UNSET
    tags: list[str] | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        checkpoint_ids: list[str] | Unset = UNSET
        if not isinstance(self.checkpoint_ids, Unset):
            checkpoint_ids = self.checkpoint_ids

        confirm: None | str | Unset
        if isinstance(self.confirm, Unset):
            confirm = UNSET
        else:
            confirm = self.confirm

        conversations: list[str] | Unset = UNSET
        if not isinstance(self.conversations, Unset):
            conversations = self.conversations

        dry_run = self.dry_run

        event_ids: list[str] | Unset = UNSET
        if not isinstance(self.event_ids, Unset):
            event_ids = self.event_ids

        memory_ids: list[str] | Unset = UNSET
        if not isinstance(self.memory_ids, Unset):
            memory_ids = self.memory_ids

        session_id: None | str | Unset
        if isinstance(self.session_id, Unset):
            session_id = UNSET
        else:
            session_id = self.session_id

        tags: list[str] | Unset = UNSET
        if not isinstance(self.tags, Unset):
            tags = self.tags

        field_dict: dict[str, Any] = {}

        field_dict.update({})
        if checkpoint_ids is not UNSET:
            field_dict["checkpoint_ids"] = checkpoint_ids
        if confirm is not UNSET:
            field_dict["confirm"] = confirm
        if conversations is not UNSET:
            field_dict["conversations"] = conversations
        if dry_run is not UNSET:
            field_dict["dry_run"] = dry_run
        if event_ids is not UNSET:
            field_dict["event_ids"] = event_ids
        if memory_ids is not UNSET:
            field_dict["memory_ids"] = memory_ids
        if session_id is not UNSET:
            field_dict["session_id"] = session_id
        if tags is not UNSET:
            field_dict["tags"] = tags

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        checkpoint_ids = cast(list[str], d.pop("checkpoint_ids", UNSET))

        def _parse_confirm(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        confirm = _parse_confirm(d.pop("confirm", UNSET))

        conversations = cast(list[str], d.pop("conversations", UNSET))

        dry_run = d.pop("dry_run", UNSET)

        event_ids = cast(list[str], d.pop("event_ids", UNSET))

        memory_ids = cast(list[str], d.pop("memory_ids", UNSET))

        def _parse_session_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        session_id = _parse_session_id(d.pop("session_id", UNSET))

        tags = cast(list[str], d.pop("tags", UNSET))

        redact_request = cls(
            checkpoint_ids=checkpoint_ids,
            confirm=confirm,
            conversations=conversations,
            dry_run=dry_run,
            event_ids=event_ids,
            memory_ids=memory_ids,
            session_id=session_id,
            tags=tags,
        )

        return redact_request

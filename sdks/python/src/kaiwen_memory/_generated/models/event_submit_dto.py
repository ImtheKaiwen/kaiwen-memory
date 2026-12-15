from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.event_client_dto import EventClientDto
    from ..models.event_source_dto import EventSourceDto
    from ..models.event_submit_dto_payload import EventSubmitDtoPayload


T = TypeVar("T", bound="EventSubmitDto")


@_attrs_define
class EventSubmitDto:
    """
    Attributes:
        client (EventClientDto):
        event_type (str): One of the nine canonical lifecycle names, for example `USER_MESSAGE_CAPTURED`.
        idempotency_key (str): Stable identity of the event within (workspace, principal).
        payload (EventSubmitDtoPayload): Untrusted data. `candidates` (and `checkpoint` for CHECKPOINT_REQUESTED) are
            the only
            structured members that cause anything to be written.
        protocol (str): `kaiwen.event/0.1`.
        source (EventSourceDto):
        event_ts (None | str | Unset):
        privacy (None | str | Unset): `local_only` (default), `trusted_agents` or `shareable`.
        project_id (None | str | Unset):
        session_id (None | str | Unset):
    """

    client: EventClientDto
    event_type: str
    idempotency_key: str
    payload: EventSubmitDtoPayload
    protocol: str
    source: EventSourceDto
    event_ts: None | str | Unset = UNSET
    privacy: None | str | Unset = UNSET
    project_id: None | str | Unset = UNSET
    session_id: None | str | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        client = self.client.to_dict()

        event_type = self.event_type

        idempotency_key = self.idempotency_key

        payload = self.payload.to_dict()

        protocol = self.protocol

        source = self.source.to_dict()

        event_ts: None | str | Unset
        if isinstance(self.event_ts, Unset):
            event_ts = UNSET
        else:
            event_ts = self.event_ts

        privacy: None | str | Unset
        if isinstance(self.privacy, Unset):
            privacy = UNSET
        else:
            privacy = self.privacy

        project_id: None | str | Unset
        if isinstance(self.project_id, Unset):
            project_id = UNSET
        else:
            project_id = self.project_id

        session_id: None | str | Unset
        if isinstance(self.session_id, Unset):
            session_id = UNSET
        else:
            session_id = self.session_id

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "client": client,
                "event_type": event_type,
                "idempotency_key": idempotency_key,
                "payload": payload,
                "protocol": protocol,
                "source": source,
            }
        )
        if event_ts is not UNSET:
            field_dict["event_ts"] = event_ts
        if privacy is not UNSET:
            field_dict["privacy"] = privacy
        if project_id is not UNSET:
            field_dict["project_id"] = project_id
        if session_id is not UNSET:
            field_dict["session_id"] = session_id

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.event_client_dto import EventClientDto
        from ..models.event_source_dto import EventSourceDto
        from ..models.event_submit_dto_payload import (
            EventSubmitDtoPayload,
        )

        d = dict(src_dict)
        client = EventClientDto.from_dict(d.pop("client"))

        event_type = d.pop("event_type")

        idempotency_key = d.pop("idempotency_key")

        payload = EventSubmitDtoPayload.from_dict(d.pop("payload"))

        protocol = d.pop("protocol")

        source = EventSourceDto.from_dict(d.pop("source"))

        def _parse_event_ts(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        event_ts = _parse_event_ts(d.pop("event_ts", UNSET))

        def _parse_privacy(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        privacy = _parse_privacy(d.pop("privacy", UNSET))

        def _parse_project_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        project_id = _parse_project_id(d.pop("project_id", UNSET))

        def _parse_session_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        session_id = _parse_session_id(d.pop("session_id", UNSET))

        event_submit_dto = cls(
            client=client,
            event_type=event_type,
            idempotency_key=idempotency_key,
            payload=payload,
            protocol=protocol,
            source=source,
            event_ts=event_ts,
            privacy=privacy,
            project_id=project_id,
            session_id=session_id,
        )

        return event_submit_dto

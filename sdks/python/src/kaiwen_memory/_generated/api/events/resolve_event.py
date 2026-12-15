from http import HTTPStatus
from typing import Any
from urllib.parse import quote

import httpx2

from ... import errors
from ...client import AuthenticatedClient, Client
from ...models.error_body import ErrorBody
from ...models.event_dto import EventDto
from ...models.resolve_event_request import ResolveEventRequest
from ...types import Response


def _get_kwargs(
    workspace_id: str,
    event_id: str,
    *,
    body: ResolveEventRequest,
) -> dict[str, Any]:
    headers: dict[str, Any] = {}

    _kwargs: dict[str, Any] = {
        "method": "post",
        "url": "/v1/workspaces/{workspace_id}/events/{event_id}/resolve".format(
            workspace_id=quote(str(workspace_id), safe=""),
            event_id=quote(str(event_id), safe=""),
        ),
    }

    _kwargs["json"] = body.to_dict()

    headers["Content-Type"] = "application/json"

    _kwargs["headers"] = headers
    return _kwargs


def _parse_response(
    *, client: AuthenticatedClient | Client, response: httpx2.Response
) -> ErrorBody | EventDto | None:
    if response.status_code == 200:
        response_200 = EventDto.from_dict(response.json())

        return response_200

    if response.status_code == 400:
        response_400 = ErrorBody.from_dict(response.json())

        return response_400

    if response.status_code == 401:
        response_401 = ErrorBody.from_dict(response.json())

        return response_401

    if response.status_code == 403:
        response_403 = ErrorBody.from_dict(response.json())

        return response_403

    if response.status_code == 404:
        response_404 = ErrorBody.from_dict(response.json())

        return response_404

    if response.status_code == 409:
        response_409 = ErrorBody.from_dict(response.json())

        return response_409

    if response.status_code == 429:
        response_429 = ErrorBody.from_dict(response.json())

        return response_429

    if response.status_code == 503:
        response_503 = ErrorBody.from_dict(response.json())

        return response_503

    if client.raise_on_unexpected_status:
        raise errors.UnexpectedStatus(response.status_code, response.content)
    else:
        return None


def _build_response(
    *, client: AuthenticatedClient | Client, response: httpx2.Response
) -> Response[ErrorBody | EventDto]:
    return Response(
        status_code=HTTPStatus(response.status_code),
        content=response.content,
        headers=response.headers,
        parsed=_parse_response(client=client, response=response),
    )


def sync_detailed(
    workspace_id: str,
    event_id: str,
    *,
    client: AuthenticatedClient,
    body: ResolveEventRequest,
) -> Response[ErrorBody | EventDto]:
    """Retry or reject a quarantined event (user workspace admin).

    Args:
        workspace_id (str):
        event_id (str):
        body (ResolveEventRequest):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[ErrorBody | EventDto]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        event_id=event_id,
        body=body,
    )

    response = client.get_httpx_client().request(
        **kwargs,
    )

    return _build_response(client=client, response=response)


def sync(
    workspace_id: str,
    event_id: str,
    *,
    client: AuthenticatedClient,
    body: ResolveEventRequest,
) -> ErrorBody | EventDto | None:
    """Retry or reject a quarantined event (user workspace admin).

    Args:
        workspace_id (str):
        event_id (str):
        body (ResolveEventRequest):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        ErrorBody | EventDto
    """

    return sync_detailed(
        workspace_id=workspace_id,
        event_id=event_id,
        client=client,
        body=body,
    ).parsed


async def asyncio_detailed(
    workspace_id: str,
    event_id: str,
    *,
    client: AuthenticatedClient,
    body: ResolveEventRequest,
) -> Response[ErrorBody | EventDto]:
    """Retry or reject a quarantined event (user workspace admin).

    Args:
        workspace_id (str):
        event_id (str):
        body (ResolveEventRequest):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[ErrorBody | EventDto]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        event_id=event_id,
        body=body,
    )

    response = await client.get_async_httpx_client().request(**kwargs)

    return _build_response(client=client, response=response)


async def asyncio(
    workspace_id: str,
    event_id: str,
    *,
    client: AuthenticatedClient,
    body: ResolveEventRequest,
) -> ErrorBody | EventDto | None:
    """Retry or reject a quarantined event (user workspace admin).

    Args:
        workspace_id (str):
        event_id (str):
        body (ResolveEventRequest):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        ErrorBody | EventDto
    """

    return (
        await asyncio_detailed(
            workspace_id=workspace_id,
            event_id=event_id,
            client=client,
            body=body,
        )
    ).parsed

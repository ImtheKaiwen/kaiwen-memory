from http import HTTPStatus
from typing import Any
from urllib.parse import quote

import httpx2

from ... import errors
from ...client import AuthenticatedClient, Client
from ...models.error_body import ErrorBody
from ...models.space_spec_dto import SpaceSpecDto
from ...models.space_status_dto import SpaceStatusDto
from ...types import Response


def _get_kwargs(
    workspace_id: str,
    *,
    body: SpaceSpecDto,
) -> dict[str, Any]:
    headers: dict[str, Any] = {}

    _kwargs: dict[str, Any] = {
        "method": "post",
        "url": "/v1/workspaces/{workspace_id}/index/spaces".format(
            workspace_id=quote(str(workspace_id), safe=""),
        ),
    }

    _kwargs["json"] = body.to_dict()

    headers["Content-Type"] = "application/json"

    _kwargs["headers"] = headers
    return _kwargs


def _parse_response(
    *, client: AuthenticatedClient | Client, response: httpx2.Response
) -> ErrorBody | SpaceStatusDto | None:
    if response.status_code == 201:
        response_201 = SpaceStatusDto.from_dict(response.json())

        return response_201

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
) -> Response[ErrorBody | SpaceStatusDto]:
    return Response(
        status_code=HTTPStatus(response.status_code),
        content=response.content,
        headers=response.headers,
        parsed=_parse_response(client=client, response=response),
    )


def sync_detailed(
    workspace_id: str,
    *,
    client: AuthenticatedClient,
    body: SpaceSpecDto,
) -> Response[ErrorBody | SpaceStatusDto]:
    """Declare an embedding space (state building) and queue every current record (workspace administrator,
    user).

    Args:
        workspace_id (str):
        body (SpaceSpecDto): The identity of an embedding space: every parameter that makes
            vectors comparable. A space is
            created once from a verified local model package (`kaiwen-memory index create-space`) and
            never changes.

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[ErrorBody | SpaceStatusDto]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        body=body,
    )

    response = client.get_httpx_client().request(
        **kwargs,
    )

    return _build_response(client=client, response=response)


def sync(
    workspace_id: str,
    *,
    client: AuthenticatedClient,
    body: SpaceSpecDto,
) -> ErrorBody | SpaceStatusDto | None:
    """Declare an embedding space (state building) and queue every current record (workspace administrator,
    user).

    Args:
        workspace_id (str):
        body (SpaceSpecDto): The identity of an embedding space: every parameter that makes
            vectors comparable. A space is
            created once from a verified local model package (`kaiwen-memory index create-space`) and
            never changes.

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        ErrorBody | SpaceStatusDto
    """

    return sync_detailed(
        workspace_id=workspace_id,
        client=client,
        body=body,
    ).parsed


async def asyncio_detailed(
    workspace_id: str,
    *,
    client: AuthenticatedClient,
    body: SpaceSpecDto,
) -> Response[ErrorBody | SpaceStatusDto]:
    """Declare an embedding space (state building) and queue every current record (workspace administrator,
    user).

    Args:
        workspace_id (str):
        body (SpaceSpecDto): The identity of an embedding space: every parameter that makes
            vectors comparable. A space is
            created once from a verified local model package (`kaiwen-memory index create-space`) and
            never changes.

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[ErrorBody | SpaceStatusDto]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        body=body,
    )

    response = await client.get_async_httpx_client().request(**kwargs)

    return _build_response(client=client, response=response)


async def asyncio(
    workspace_id: str,
    *,
    client: AuthenticatedClient,
    body: SpaceSpecDto,
) -> ErrorBody | SpaceStatusDto | None:
    """Declare an embedding space (state building) and queue every current record (workspace administrator,
    user).

    Args:
        workspace_id (str):
        body (SpaceSpecDto): The identity of an embedding space: every parameter that makes
            vectors comparable. A space is
            created once from a verified local model package (`kaiwen-memory index create-space`) and
            never changes.

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        ErrorBody | SpaceStatusDto
    """

    return (
        await asyncio_detailed(
            workspace_id=workspace_id,
            client=client,
            body=body,
        )
    ).parsed

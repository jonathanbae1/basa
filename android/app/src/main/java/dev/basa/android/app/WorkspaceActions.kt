package dev.basa.android.app

import org.json.JSONObject

internal fun renameCommand(id: String, title: String): JSONObject =
    command("page.rename", JSONObject().put("id", id).put("title", title))

internal fun duplicateCommand(id: String, newId: String): JSONObject =
    command("page.duplicate", JSONObject().put("id", id).put("newId", newId))

internal fun moveCommand(id: String, parentId: String?): JSONObject =
    command("page.move", JSONObject().put("id", id).put("parentId", parentId ?: JSONObject.NULL))

internal fun trashCommand(id: String): JSONObject =
    command("page.trash", JSONObject().put("id", id))

internal fun favoriteCommand(id: String, pinned: Boolean): JSONObject =
    command("page.setFavorite", JSONObject().put("id", id).put("favorite", pinned))

internal fun folderCommand(id: String, folder: Boolean): JSONObject =
    command("page.setFolder", JSONObject().put("id", id).put("folder", folder))

internal fun iconCommand(id: String, icon: String?): JSONObject =
    command("page.setIcon", JSONObject().put("id", id).put("icon", icon ?: JSONObject.NULL))

internal fun coverCommand(id: String, cover: String?): JSONObject =
    command("page.setCover", JSONObject().put("id", id).put("cover", cover ?: JSONObject.NULL))

internal fun templateCommand(id: String, pageId: String): JSONObject =
    command("page.saveAsTemplate", JSONObject().put("id", id).put("pageId", pageId))

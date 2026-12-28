package dev.basa.android.assistant

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiAssistantCommand
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantEvent
import uniffi.basa_ffi.FfiAssistantProvider
import uniffi.basa_ffi.FfiAssistantRole
import uniffi.basa_ffi.FfiAssistantScope
import uniffi.basa_ffi.FfiPageRef

class AssistantRequestTest {
    private val provided = AssistantSentContext(
        scope = FfiAssistantScope.PROVIDED,
        pageId = null,
        addedPageIds = emptyList(),
        quoteFingerprint = null,
        calendar = false,
        selection = null,
    )

    private fun exchange(
        prompt: String,
        answer: String,
        context: AssistantSentContext = provided,
        editIds: List<String> = emptyList(),
        notices: List<String> = emptyList(),
        filing: Boolean = false,
        uncertain: Boolean = notices.isNotEmpty(),
    ) = AssistantExchange(
        id = "e-$prompt",
        prompt = prompt,
        answer = answer,
        pages = emptyList(),
        editIds = editIds,
        notices = notices,
        lookups = emptyList(),
        drafts = emptyList(),
        plainText = true,
        allowEdits = false,
        uncertain = uncertain,
        filing = filing,
        atMs = 1L,
        context = context,
    )

    @Test
    fun narrowingDropsEarlierCalendarAndDisconnectedContext() {
        val workspace = provided.copy(scope = FfiAssistantScope.WORKSPACE)
        val calendar = provided.copy(calendar = true)
        val rooted = provided.copy(addedPageIds = listOf("root"))

        val (workspaceHistory, workspaceOmitted) = eligibleHistory(
            listOf(exchange("q1", "a1", workspace), exchange("q2", "a2", workspace)),
            provided,
        )
        assertTrue(workspaceHistory.isEmpty())
        assertTrue(workspaceOmitted)

        val (calendarHistory, calendarOmitted) = eligibleHistory(
            listOf(exchange("q1", "a1", calendar), exchange("q2", "a2", provided)),
            provided,
        )
        assertEquals(listOf("q2", "a2"), calendarHistory.map { it.text })
        assertEquals(listOf(FfiAssistantRole.PERSON, FfiAssistantRole.ASSISTANT), calendarHistory.map { it.role })
        assertTrue(calendarOmitted)

        val (rootHistory, rootOmitted) = eligibleHistory(
            listOf(exchange("q1", "a1", rooted), exchange("q2", "a2", provided)),
            provided,
        )
        assertEquals(listOf("q2", "a2"), rootHistory.map { it.text })
        assertTrue(rootOmitted)

        val connected = provided.copy(addedPageIds = listOf("root"))
        val (connectedHistory, connectedOmitted) = eligibleHistory(
            listOf(exchange("q1", "a1", rooted), exchange("q2", "a2", provided)),
            connected,
        )
        assertEquals(4, connectedHistory.size)
        assertFalse(connectedOmitted)

        val pageContext = provided.copy(pageId = "page-a", quoteFingerprint = selectionFingerprint("quote"), selection = "quote")
        val (pageHistory, _) = eligibleHistory(listOf(exchange("q1", "a1", pageContext)), provided)
        assertTrue(pageHistory.isEmpty())
        val otherPage = provided.copy(pageId = "page-b", quoteFingerprint = selectionFingerprint("quote"), selection = "quote")
        val (sameQuoteHistory, _) = eligibleHistory(listOf(exchange("q1", "a1", pageContext)), otherPage)
        assertTrue(sameQuoteHistory.isEmpty())
        val samePage = provided.copy(pageId = "page-a", quoteFingerprint = selectionFingerprint("quote"), selection = "quote")
        val (sameHistory, _) = eligibleHistory(listOf(exchange("q1", "a1", pageContext)), samePage)
        assertEquals(2, sameHistory.size)
    }

    @Test
    fun unknownScopeAndUnverifiableQuoteAreNeverReplayed() {
        val unknown = provided.copy(scope = null)
        val (unknownHistory, unknownOmitted) = eligibleHistory(listOf(exchange("q1", "a1", unknown)), provided)
        assertTrue(unknownHistory.isEmpty())
        assertTrue(unknownOmitted)

        val loadedQuote = provided.copy(quoteFingerprint = selectionFingerprint("saved"), selection = null)
        val withSelection = provided.copy(quoteFingerprint = selectionFingerprint("saved"), selection = "saved")
        val (quoteHistory, quoteOmitted) = eligibleHistory(listOf(exchange("q1", "a1", loadedQuote)), withSelection)
        assertTrue(quoteHistory.isEmpty())
        assertTrue(quoteOmitted)
    }

    @Test
    fun pagePromptStaysReviewOnlyOnResume() {
        val conversation = AssistantConversation(
            id = "conversation-1",
            pageOrigin = true,
            pagePrompt = "Check this note",
            exchanges = listOf(exchange("Check this note", "Done")),
            model = "model-a",
            who = "who-a",
            createdAt = 1L,
            updatedAt = 2L,
        )
        conversation.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.REVIEW, conversation.editMode)
        assertTrue(conversation.allowEdits)
        assertTrue(conversation.proposeOnly)

        val restored = decodeConversation(encodeConversation(conversation, 2L), "conversation-1")
        assertTrue(restored.pageOrigin)
        restored.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.REVIEW, restored.editMode)
        assertTrue(restored.proposeOnly)

        val sent = sentFor(
            conversation = restored,
            allowEdits = restored.allowEdits,
            proposeOnly = restored.proposeOnly,
        )
        val request = request("request-1", sent)
        assertEquals("request-1", request.requestId)
        assertTrue(request.allowEdits)
        assertTrue(request.proposeOnly)
    }

    @Test
    fun oneSendPrivilegeExpiresEvenOnFailure() {
        val conversation = AssistantConversation(id = "conversation-2", model = "m", who = "w")
        conversation.mode = AssistantEditMode.REVIEW
        conversation.chooseMode(AssistantEditMode.SAVE_TEXT, once = true)
        assertEquals(AssistantEditMode.SAVE_TEXT, conversation.editMode)
        assertFalse(conversation.proposeOnly)

        // A dispatch consumes the one-send override before the provider answers, so a failure keeps the safe mode.
        conversation.consumeNextMode()
        assertEquals(AssistantEditMode.REVIEW, conversation.editMode)
        assertTrue(conversation.proposeOnly)
        assertTrue(conversation.allowEdits)

        val answersOnly = AssistantConversation(id = "conversation-3")
        answersOnly.mode = AssistantEditMode.ANSWERS
        answersOnly.chooseMode(AssistantEditMode.SAVE_TEXT, once = true)
        assertEquals(AssistantEditMode.SAVE_TEXT, answersOnly.editMode)
        answersOnly.consumeNextMode()
        assertEquals(AssistantEditMode.ANSWERS, answersOnly.editMode)
        assertFalse(answersOnly.allowEdits)

        val pageOrigin = AssistantConversation(id = "conversation-4", pageOrigin = true)
        pageOrigin.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.REVIEW, pageOrigin.editMode)
        assertTrue(pageOrigin.proposeOnly)

        var readOnly = true
        val deviceReadOnly = AssistantConversation(id = "conversation-5")
        deviceReadOnly.readOnly = { readOnly }
        deviceReadOnly.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.REVIEW, deviceReadOnly.editMode)
        assertTrue(deviceReadOnly.proposeOnly)
        readOnly = false
    }

    @Test
    fun reloadKeepsForeignConversationAnswersOnly() {
        val conversation = AssistantConversation(id = "conversation-10", model = "m", who = "who-a")
        conversation.mode = AssistantEditMode.SAVE_TEXT
        assertEquals(AssistantEditMode.SAVE_TEXT, conversation.editMode)
        conversation.refreshForeign("who-b")
        assertTrue(conversation.foreign)
        assertEquals(AssistantEditMode.ANSWERS, conversation.editMode)
        assertNull(conversation.nextMode)
        conversation.mode = AssistantEditMode.SAVE_TEXT
        conversation.refreshForeign("who-a")
        assertFalse(conversation.foreign)
        assertEquals(AssistantEditMode.SAVE_TEXT, conversation.editMode)
    }

    @Test
    fun oneTimeGrantIsConsumedOnceByItsIdentity() {
        val conversation = AssistantConversation(id = "conversation-11", model = "m", who = "w")
        conversation.mode = AssistantEditMode.REVIEW
        conversation.chooseMode(AssistantEditMode.SAVE_TEXT, once = true)
        val preview = conversation.controlState()
        assertNotNull(preview.grantId)
        assertEquals(AssistantEditMode.SAVE_TEXT, preview.editMode)
        assertTrue(conversation.claimSend(preview))
        assertEquals(AssistantEditMode.REVIEW, conversation.editMode)
        assertFalse(conversation.claimSend(preview))

        val persistent = AssistantConversation(id = "conversation-12", model = "m", who = "w")
        persistent.mode = AssistantEditMode.SAVE_TEXT
        val persistentControls = persistent.controlState()
        assertNull(persistentControls.grantId)
        assertTrue(persistent.claimSend(persistentControls))
        assertEquals(AssistantEditMode.SAVE_TEXT, persistent.editMode)
        assertTrue(persistent.claimSend(persistentControls))

        val changed = AssistantConversation(id = "conversation-13", model = "m", who = "w")
        changed.mode = AssistantEditMode.REVIEW
        changed.chooseMode(AssistantEditMode.SAVE_TEXT, once = true)
        val beforeScope = changed.controlState()
        changed.connections = listOf("extra")
        assertFalse(changed.claimSend(beforeScope))
        assertEquals(AssistantEditMode.SAVE_TEXT, changed.editMode)
    }

    @Test
    fun retryIntersectsRemovedPageSelectionAndConnections() {
        val last = AssistantSentContext(
            scope = FfiAssistantScope.WORKSPACE,
            pageId = "page-1",
            addedPageIds = listOf("page-1", "root-2"),
            quoteFingerprint = selectionFingerprint("quote"),
            calendar = false,
            selection = "quote",
        )
        val kept = retryScope(last, "page-1", true, "quote", true, listOf("page-1", "root-2"), true) { true }
        assertEquals("page-1", kept.pageId)
        assertEquals("quote", kept.selection)
        assertEquals(listOf("page-1", "root-2"), kept.connections)
        assertEquals(FfiAssistantScope.WORKSPACE, kept.scope)

        val removedPage = retryScope(last, "page-1", false, "quote", true, listOf("page-1", "root-2"), true) { true }
        assertNull(removedPage.pageId)
        assertNull(removedPage.selection)
        assertEquals(listOf("page-1", "root-2"), removedPage.connections)

        val narrowed = retryScope(last, "page-1", true, "quote", false, listOf("root-2"), false) { it != "page-1" }
        assertNull(narrowed.pageId)
        assertNull(narrowed.selection)
        assertEquals(listOf("root-2"), narrowed.connections)
        assertEquals(FfiAssistantScope.PROVIDED, narrowed.scope)
    }

    @Test
    fun foreignModelCannotInheritTurns() {
        val config = FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://example.com/v1", "model-a")
        val whoA = assistantIdentityWho(config, "generation-a")
        val whoModelB = assistantIdentityWho(config.copy(model = "model-b"), "generation-a")
        val whoKeyB = assistantIdentityWho(config, "generation-b")
        assertTrue(whoA != whoModelB)
        assertTrue(whoA != whoKeyB)

        val conversation = AssistantConversation(
            id = "conversation-6",
            exchanges = listOf(exchange("q", "a")),
            model = "model-a",
            who = whoA,
        )
        assertFalse(conversationIsForeign(conversation, whoA))
        assertTrue(conversationIsForeign(conversation, whoModelB))
        assertTrue(conversationIsForeign(conversation, whoKeyB))
        assertTrue(conversationIsForeign(conversation, ""))

        val restored = decodeConversation(encodeConversation(conversation))
        assertEquals(whoA, restored.who)
        assertEquals("model-a", restored.model)
        assertTrue(conversationIsForeign(restored, whoModelB))
        assertFalse(conversationIsForeign(restored, whoA))
    }

    @Test
    fun requestKeepsNamedArgumentsAndSnapshotsLists() {
        val events = mutableListOf(FfiAssistantEvent("Meeting", "2026-12-28", "2026-12-29", "Work"))
        val turns = mutableListOf(
            uniffi.basa_ffi.FfiAssistantTurn(FfiAssistantRole.PERSON, "Hi"),
            uniffi.basa_ffi.FfiAssistantTurn(FfiAssistantRole.ASSISTANT, "Hello"),
        )
        val sent = Sent(
            prompt = "What is open?",
            scope = FfiAssistantScope.WORKSPACE,
            events = events,
            localDate = "2026-12-28",
            pageId = "page-1",
            addedPageIds = listOf("page-1", "root-2"),
            selection = "quote",
            history = turns,
            allowEdits = true,
            proposeOnly = false,
            conversationId = "conversation-7",
            replaceLast = false,
            historyOmitted = true,
            filing = false,
            editMode = AssistantEditMode.SAVE_TEXT,
            config = FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://example.com/v1", "m"),
            identity = "who",
            quoteFingerprint = selectionFingerprint("quote"),
            calendarIncluded = true,
            pageIncluded = true,
            pageOrigin = false,
            controls = AssistantControlState(
                editMode = AssistantEditMode.SAVE_TEXT,
                grantId = null,
                pageId = "page-1",
                includePage = true,
                selection = "quote",
                includeSelection = true,
                connections = listOf("page-1", "root-2"),
                searchWorkspace = true,
                includeCalendar = false,
                filing = false,
                draft = "What is open?",
            ),
            generation = 0uL,
            calendarGeneration = null,
        )
        val request = request("request-2", sent)
        events.clear()
        turns.clear()
        assertEquals("request-2", request.requestId)
        assertEquals(FfiAssistantScope.WORKSPACE, request.scope)
        assertEquals(1, request.events.size)
        assertEquals("Meeting", request.events[0].title)
        assertEquals("2026-12-28", request.localDate)
        assertEquals("What is open?", request.prompt)
        assertEquals("page-1", request.pageId)
        assertEquals(listOf("page-1", "root-2"), request.addedPageIds)
        assertEquals("quote", request.selection)
        assertEquals(2, request.history.size)
        assertTrue(request.allowEdits)
        assertFalse(request.proposeOnly)

        val providedSent = sent.copyForTest(scope = FfiAssistantScope.PROVIDED)
        assertTrue(request("request-3", providedSent).events.isEmpty())
    }

    @Test
    fun endpointsResolvePresetsLocalServersAndIPv6() {
        assertEquals("https://api.openai.com/v1", AssistantService.OPEN_AI.endpoint("ignored"))
        assertEquals("https://api.anthropic.com/v1", AssistantService.CLAUDE.endpoint(""))
        assertEquals("https://generativelanguage.googleapis.com/v1beta/openai", AssistantService.GEMINI.endpoint(""))
        assertEquals("https://openrouter.ai/api/v1", AssistantService.OPEN_ROUTER.endpoint(""))

        assertEquals("http://mybox:11434/v1", AssistantService.OLLAMA.endpoint("mybox"))
        assertEquals("http://mybox:11434/v1", AssistantService.OLLAMA.endpoint(" mybox "))
        assertEquals("http://mybox:9999/v1", AssistantService.OLLAMA.endpoint("mybox:9999"))
        assertEquals("http://mybox/v1", AssistantService.OLLAMA.endpoint("mybox/v1"))
        assertEquals("http://localhost:1234/v1", AssistantService.LM_STUDIO.endpoint("localhost"))
        assertEquals("http://[::1]:11434/v1", AssistantService.OLLAMA.endpoint("::1"))
        assertEquals("http://[::1]:11434/v1", AssistantService.OLLAMA.endpoint("[::1]"))
        assertEquals("http://[::1]:9999/v1", AssistantService.OLLAMA.endpoint("[::1]:9999"))
        assertEquals("http://example.com:1234/custom/v1", AssistantService.OLLAMA.endpoint("http://example.com:1234/custom/v1"))

        assertEquals("https://example.com", AssistantService.OTHER.endpoint("example.com"))
        assertEquals("https://example.com/v1", AssistantService.OTHER.endpoint("example.com/v1"))
        assertEquals("https://[2001:db8::1]", AssistantService.OTHER.endpoint("2001:db8::1"))
        assertEquals("http://localhost:11434/v1", AssistantService.OTHER.endpoint("http://localhost:11434/v1"))

        assertEquals(AssistantService.OPEN_AI to "", AssistantService.matching("https://api.openai.com/v1"))
        assertEquals(AssistantService.OLLAMA to "localhost", AssistantService.matching("http://localhost:11434/v1"))
        assertEquals(AssistantService.LM_STUDIO to "localhost", AssistantService.matching("http://localhost:1234/v1"))
        assertEquals(AssistantService.OLLAMA to "::1", AssistantService.matching("http://[::1]:11434/v1"))
        assertEquals(AssistantService.OTHER to "https://example.com/v1", AssistantService.matching("https://example.com/v1"))
    }

    @Test
    fun endpointValidationMatchesLocalOnlyCleartextRule() {
        assertEquals(AssistantEndpointProblem.MISSING, assistantEndpointProblem("  ", false))
        assertEquals(AssistantEndpointProblem.BAD_SCHEME, assistantEndpointProblem("ftp://localhost/v1", false))
        assertEquals(AssistantEndpointProblem.USER_INFO, assistantEndpointProblem("https://user:pass@example.com/v1", false))
        assertEquals(AssistantEndpointProblem.QUERY, assistantEndpointProblem("https://example.com/v1?x=1", false))
        assertEquals(AssistantEndpointProblem.FRAGMENT, assistantEndpointProblem("https://example.com/v1#a", false))
        assertEquals(AssistantEndpointProblem.CONTROL, assistantEndpointProblem("https://example.com/v1\nx", false))
        assertEquals(AssistantEndpointProblem.BAD_HOST, assistantEndpointProblem("https:///v1", false))
        assertEquals(AssistantEndpointProblem.BAD_HOST, assistantEndpointProblem("https://example.com:99999/v1", false))
        assertEquals(AssistantEndpointProblem.HTTP_NOT_LOCAL, assistantEndpointProblem("http://example.com/v1", false))
        assertEquals(AssistantEndpointProblem.KEY_ON_HTTP, assistantEndpointProblem("http://localhost:11434/v1", true))
        assertNull(assistantEndpointProblem("http://localhost:11434/v1", false))
        assertNull(assistantEndpointProblem("http://192.168.0.5:11434/v1", false))
        assertNull(assistantEndpointProblem("http://[fe80::1]:11434/v1", false))
        assertNull(assistantEndpointProblem("https://example.com/v1", true))
        assertNull(assistantEndpointProblem("https://user-name.example.com/v1", true))
    }

    @Test
    fun historyRoundTripKeepsFieldsAndUnreadableFilesAreRetained() {
        val directory = Files.createTempDirectory("basa-assistant-history").toFile()
        try {
            val pages = listOf(FfiPageRef("p1", "Page One", "doc", listOf("Root"), 123.0))
            val drafts = listOf(FfiAssistantEvent("Draft", "2026-12-28", "2026-12-29", "Work"))
            val sentContext = AssistantSentContext(
                scope = FfiAssistantScope.WORKSPACE,
                pageId = "p1",
                addedPageIds = listOf("root"),
                quoteFingerprint = selectionFingerprint("selected"),
                calendar = true,
                selection = null,
            )
            val conversation = AssistantConversation(
                id = "conversation-8",
                pageOrigin = true,
                pagePrompt = null,
                exchanges = listOf(
                    AssistantExchange(
                        id = "e1",
                        prompt = "question",
                        answer = "answer",
                        pages = pages,
                        editIds = listOf("edit-1"),
                        notices = listOf("notice"),
                        lookups = listOf("lookup"),
                        drafts = drafts,
                        plainText = false,
                        allowEdits = true,
                        uncertain = true,
                        filing = true,
                        atMs = 500L,
                        context = sentContext,
                    ),
                ),
                savedPageId = "saved-page",
                savedCount = 1,
                model = "model-a",
                who = "who-a",
                createdAt = 400L,
                updatedAt = 500L,
            )
            val history = AssistantHistory(directory)
            history.keep(conversation)
            val broken = File(directory, "conversations/broken.json")
            broken.writeText("{")
            val loaded = history.load()
            assertEquals(1, loaded.conversations.size)
            assertTrue(loaded.problems.any { it.contains("broken.json") })
            assertTrue(broken.exists())
            val restored = loaded.conversations.single()
            assertEquals("conversation-8", restored.id)
            assertTrue(restored.pageOrigin)
            assertEquals("saved-page", restored.savedPageId)
            assertEquals(1, restored.savedCount)
            assertEquals("model-a", restored.model)
            assertEquals("who-a", restored.who)
            val item = restored.exchanges.single()
            assertEquals("question", item.prompt)
            assertEquals("answer", item.answer)
            assertEquals(listOf("edit-1"), item.editIds)
            assertEquals(listOf("notice"), item.notices)
            assertEquals(listOf("lookup"), item.lookups)
            assertEquals("Draft", item.drafts.single().title)
            assertEquals("p1", item.pages.single().id)
            assertEquals("Page One", item.pages.single().title)
            assertEquals("Root", item.pages.single().path.single())
            assertTrue(item.uncertain)
            assertTrue(item.filing)
            assertFalse(item.plainText)
            assertTrue(item.allowEdits)
            assertEquals(FfiAssistantScope.WORKSPACE, item.context.scope)
            assertEquals(listOf("root"), item.context.addedPageIds)
            assertTrue(item.context.calendar)
            assertNull(item.context.selection)
            assertNotNull(item.context.quoteFingerprint)

            history.forget("conversation-8")
            assertFalse(File(directory, "conversations/conversation-8.json").exists())
            assertTrue(broken.exists())
        } finally {
            directory.deleteRecursively()
        }
    }

    @Test
    fun historyKeepsNewestFiftyAndLeavesUnreadableFiles() {
        val directory = Files.createTempDirectory("basa-assistant-history-limit").toFile()
        try {
            val history = AssistantHistory(directory)
            val folder = File(directory, "conversations")
            folder.mkdirs()
            for (index in 0 until 53) {
                val conversation = AssistantConversation(
                    id = "conversation-$index",
                    exchanges = listOf(exchange("q$index", "a$index")),
                    updatedAt = 1000L + index,
                    createdAt = 1000L + index,
                )
                history.keep(conversation)
            }
            val broken = File(folder, "broken.json")
            broken.writeText("not json")
            val loaded = history.load()
            assertEquals(HISTORY_KEPT, loaded.conversations.size)
            assertEquals("conversation-52", loaded.conversations.first().id)
            assertEquals("conversation-3", loaded.conversations.last().id)
            assertTrue(broken.exists())
            assertTrue(loaded.problems.isNotEmpty())
        } finally {
            directory.deleteRecursively()
        }
    }

    @Test
    fun validatedConfigRejectsUnsupportedProvidersAndBadAddresses() {
        val normalized = validatedAssistantConfig(
            FfiAssistantConfig(
                FfiAssistantProvider.OPEN_AI_COMPATIBLE,
                " https://example.com/v1 ",
                " model-a ",
                command = null,
                viaOrca = false,
            ),
            requireModel = true,
        )
        assertEquals("https://example.com/v1", normalized.baseUrl)
        assertEquals("model-a", normalized.model)
        assertEquals(FfiAssistantProvider.OPEN_AI_COMPATIBLE, normalized.provider)
        assertNull(normalized.command)
        assertFalse(normalized.viaOrca)

        fun problem(config: FfiAssistantConfig, requireModel: Boolean = true): AssistantSettingsProblem? = try {
            validatedAssistantConfig(config, requireModel)
            null
        } catch (error: AssistantSettingsException) {
            error.problem
        }

        assertEquals(
            AssistantSettingsProblem.UNSUPPORTED_PROVIDER,
            problem(FfiAssistantConfig(FfiAssistantProvider.CODEX, "https://example.com/v1", "m")),
        )
        assertEquals(
            AssistantSettingsProblem.UNSUPPORTED_PROVIDER,
            problem(
                FfiAssistantConfig(
                    FfiAssistantProvider.OPEN_AI_COMPATIBLE,
                    "https://example.com/v1",
                    "m",
                    command = FfiAssistantCommand("x", "y", emptyList()),
                ),
            ),
        )
        assertEquals(
            AssistantSettingsProblem.UNSUPPORTED_PROVIDER,
            problem(
                FfiAssistantConfig(
                    FfiAssistantProvider.OPEN_AI_COMPATIBLE,
                    "https://example.com/v1",
                    "m",
                    viaOrca = true,
                ),
            ),
        )
        assertEquals(
            AssistantSettingsProblem.NO_MODEL,
            problem(FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://example.com/v1", "  ")),
        )
        assertNull(
            problem(
                FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://example.com/v1", ""),
                requireModel = false,
            ),
        )
        assertEquals(
            AssistantSettingsProblem.HTTPS_REQUIRED,
            problem(FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "http://example.com/v1", "m")),
        )
        assertEquals(
            AssistantSettingsProblem.ADDRESS_INVALID,
            problem(FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "https://user@example.com/v1", "m")),
        )
        assertNull(
            problem(FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE, "http://localhost:11434/v1", "m")),
        )
    }

    @Test
    fun detailSanitizerRedactsSecretsAndControls() {
        val clean = sanitizeDetail("Failed with key sk-secret12345 and Bearer abc.def\n\u0007", "sk-secret12345")
        assertNotNull(clean)
        assertFalse(clean!!.contains("sk-secret12345"))
        assertFalse(clean.contains("abc.def"))
        assertFalse(clean.contains("\u0007"))
    }

    @Test
    fun conversationClearsDraftOnAnswerAndForgetsDismissedEdit() {
        val conversation = AssistantConversation(id = "conversation-9", draft = "prompt", selection = "quote")
        conversation.filing = true
        conversation.answered(
            "prompt",
            exchange("prompt", "answer", editIds = listOf("edit-1")),
        )
        assertEquals(1, conversation.exchanges.size)
        assertEquals("", conversation.draft)
        assertNull(conversation.selection)
        assertFalse(conversation.filing)
        assertTrue(conversation.forgetEdit("edit-1"))
        assertTrue(conversation.exchanges.single().editIds.isEmpty())
        assertFalse(conversation.forgetEdit("edit-1"))
    }

    @Test
    fun keyChoiceNeverPrintsTheSecret() {
        val choice = KeyChoice.Replace("sk-secret-value")
        assertFalse(choice.toString().contains("sk-secret-value"))
        assertEquals("Keep", KeyChoice.Keep.toString())
        assertEquals("Remove", KeyChoice.Remove.toString())
    }

    private val dummyConfig = FfiAssistantConfig(
        FfiAssistantProvider.OPEN_AI_COMPATIBLE,
        "https://api.openai.com/v1",
        "model-a",
    )

    private fun sentFor(
        conversation: AssistantConversation,
        allowEdits: Boolean,
        proposeOnly: Boolean,
    ): Sent = Sent(
        prompt = "next",
        scope = FfiAssistantScope.PROVIDED,
        events = emptyList(),
        localDate = "2026-12-28",
        pageId = null,
        addedPageIds = emptyList(),
        selection = null,
        history = emptyList(),
        allowEdits = allowEdits,
        proposeOnly = proposeOnly,
        conversationId = conversation.id,
        replaceLast = false,
        historyOmitted = false,
        filing = false,
        editMode = conversation.editMode,
        config = dummyConfig,
        identity = conversation.who,
        quoteFingerprint = null,
        calendarIncluded = false,
        pageIncluded = false,
        pageOrigin = conversation.pageOrigin,
        controls = conversation.controlState(),
        generation = 0uL,
        calendarGeneration = null,
    )

    private fun Sent.copyForTest(scope: FfiAssistantScope): Sent = Sent(
        prompt = prompt,
        scope = scope,
        events = events,
        localDate = localDate,
        pageId = pageId,
        addedPageIds = addedPageIds,
        selection = selection,
        history = history,
        allowEdits = allowEdits,
        proposeOnly = proposeOnly,
        conversationId = conversationId,
        replaceLast = replaceLast,
        historyOmitted = historyOmitted,
        filing = filing,
        editMode = editMode,
        config = config,
        identity = identity,
        quoteFingerprint = quoteFingerprint,
        calendarIncluded = calendarIncluded,
        pageIncluded = pageIncluded,
        pageOrigin = pageOrigin,
        controls = controls,
        generation = generation,
        calendarGeneration = calendarGeneration,
    )
}

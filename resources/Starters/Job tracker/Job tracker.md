---
title: Job tracker
icon: "💼"
kind: database
database:
  description: "Track roles from the first look to an offer: what to do next, what you applied to, and where each application stands."
  properties:
    - id: role
      name: "Role"
      type: text
    - id: status
      name: "Status"
      type: select
      options:
        - {id: to-review, name: "To Review", color: yellow}
        - {id: new, name: "New", color: gray}
        - {id: ready-to-apply, name: "Ready to Apply", color: blue}
        - {id: in-review, name: "In Review", color: yellow}
        - {id: applied, name: "Applied", color: green}
        - {id: interviewing, name: "Interviewing", color: purple}
        - {id: tailoring, name: "Tailoring", color: orange}
        - {id: offer, name: "Offer", color: pink}
        - {id: rejected, name: "Rejected", color: brown}
        - {id: stalled, name: "Stalled", color: gray}
        - {id: archived, name: "Archived", color: gray}
        - {id: posting-closed, name: "Posting Closed", color: gray}
        - {id: hiring-paused, name: "Hiring Paused", color: orange}
        - {id: not-pursued, name: "Not Pursued", color: gray}
        - {id: ghosted, name: "Ghosted", color: gray}
    - id: stageDetail
      name: "Stage Detail"
      type: select
      options:
        - {id: applied-resume-review, name: "Applied - Resume Review", color: gray}
        - {id: recruiter-screen-scheduled, name: "Recruiter Screen - Scheduled", color: blue}
        - {id: recruiter-screen-completed, name: "Recruiter Screen - Completed", color: blue}
        - {id: hiring-manager-review, name: "Hiring Manager Review", color: yellow}
        - {id: 1st-interview-scheduled, name: "1st Interview - Scheduled", color: purple}
        - {id: 1st-interview-completed, name: "1st Interview - Completed", color: purple}
        - {id: assignment-case-study-in-progress, name: "Assignment / Case Study - In Progress", color: orange}
        - {id: assignment-case-study-submitted, name: "Assignment / Case Study - Submitted", color: orange}
        - {id: 2nd-interview-scheduled, name: "2nd Interview - Scheduled", color: purple}
        - {id: 2nd-interview-completed, name: "2nd Interview - Completed", color: purple}
        - {id: final-interview-scheduled, name: "Final Interview - Scheduled", color: pink}
        - {id: final-interview-completed, name: "Final Interview - Completed", color: pink}
        - {id: offer-negotiation, name: "Offer Negotiation", color: green}
        - {id: rejected-resume-review, name: "Rejected - Resume Review", color: brown}
        - {id: rejected-recruiter-screen, name: "Rejected - Recruiter Screen", color: brown}
        - {id: rejected-hiring-manager-review, name: "Rejected - Hiring Manager Review", color: brown}
        - {id: rejected-1st-interview, name: "Rejected - 1st Interview", color: brown}
        - {id: rejected-assignment-case-study, name: "Rejected - Assignment / Case Study", color: brown}
        - {id: rejected-2nd-interview, name: "Rejected - 2nd Interview", color: brown}
        - {id: rejected-final-interview, name: "Rejected - Final Interview", color: brown}
        - {id: archived-posting-closed, name: "Archived - Posting Closed", color: gray}
        - {id: archived-no-longer-pursuing, name: "Archived - No Longer Pursuing", color: gray}
        - {id: withdrawn, name: "Withdrawn", color: gray}
        - {id: preparing-application, name: "Preparing Application", color: orange}
        - {id: stage-unverified, name: "Stage Unverified", color: yellow}
    - id: appliedDate
      name: "Applied Date"
      type: date
      dateFormat: "MMM d"
    - id: nextAction
      name: "Next Action"
      type: text
    - id: nextActionDate
      name: "Next Action Date"
      type: date
      description: "Only set an agreed or evidenced next-action date; blank means not scheduled"
    - id: followUpDue
      name: "Follow-up Due"
      type: formula
      formula: "and(not(empty(prop(\"Next Action Date\"))), dateStart(prop(\"Next Action Date\")) <= today(), prop(\"Status\") != \"Rejected\", prop(\"Status\") != \"Archived\")"
      result: checkbox
      description: "Dynamic helper: a recorded next action is due today or overdue; closed records excluded"
    - id: location
      name: "Location"
      type: text
    - id: evidenceStatus
      name: "Evidence Status"
      type: select
      description: "Evidence confidence, not application outcome. Evidence linked does not itself mean verified"
      options:
        - {id: not-reviewed, name: "Not reviewed", color: gray}
        - {id: needs-verification, name: "Needs verification", color: yellow}
        - {id: evidence-linked, name: "Evidence linked", color: blue}
        - {id: verified, name: "Verified", color: green}
    - id: evidenceLink
      name: "Evidence Link"
      type: url
      description: "Direct link to submission, interview or outcome evidence; leave blank when unavailable"
    - id: relatedMaterials
      name: "Related Materials"
      type: text
      description: "Links to exact submitted resume, preparation, assignment and other application materials. Do not infer which version was submitted"
    - id: postingUrl
      name: "Posting URL"
      type: url
    - id: workMode
      name: "Work Mode"
      type: select
      options:
        - {id: remote, name: "Remote", color: green}
        - {id: hybrid, name: "Hybrid", color: blue}
        - {id: onsite, name: "Onsite", color: orange}
        - {id: unknown, name: "Unknown", color: gray}
    - id: fitScore
      name: "Fit Score"
      type: number
    - id: rejectionAnalysis
      name: "Rejection Analysis"
      type: text
    - id: estimatedSalaryRange
      name: "Estimated Salary Range"
      type: text
    - id: source
      name: "Source"
      type: select
      options:
        - {id: linkedin, name: "LinkedIn", color: blue}
        - {id: recruiter, name: "Recruiter", color: green}
        - {id: direct, name: "Direct", color: orange}
        - {id: other, name: "Other", color: gray}
        - {id: company-site, name: "Company Site", color: green}
    - id: compensationSignal
      name: "Compensation Signal"
      type: select
      options:
        - {id: very-high, name: "Very High", color: red}
        - {id: high, name: "High", color: green}
        - {id: moderate, name: "Moderate", color: yellow}
        - {id: worth-considering, name: "Worth Considering", color: blue}
        - {id: unknown, name: "Unknown", color: gray}
    - id: portfolioAngle
      name: "Portfolio Angle"
      type: text
    - id: resumeAngle
      name: "Resume Angle"
      type: text
    - id: risks
      name: "Risks"
      type: text
    - id: companyTier
      name: "Company Tier"
      type: select
      options:
        - {id: big-tech, name: "Big Tech", color: blue}
        - {id: startup, name: "Startup", color: purple}
        - {id: enterprise, name: "Enterprise", color: green}
        - {id: consumer, name: "Consumer", color: pink}
        - {id: other, name: "Other", color: gray}
    - id: lastUpdated
      name: "Last Updated"
      type: edited
    - id: dateFound
      name: "Date Found"
      type: date
    - id: priority
      name: "Priority"
      type: select
      options:
        - {id: high, name: "High", color: red}
        - {id: medium, name: "Medium", color: yellow}
        - {id: low, name: "Low", color: gray}
    - id: jobPostDate
      name: "Job Post Date"
      type: date
    - id: pipelineTemperature
      name: "Pipeline Temperature"
      type: select
      options:
        - {id: hot, name: "Hot", color: red}
        - {id: warm, name: "Warm", color: orange}
        - {id: cooling, name: "Cooling", color: yellow}
        - {id: cold, name: "Cold", color: blue}
    - id: notes
      name: "Notes"
      type: text
  views:
    - id: v1
      name: "Action queue"
      type: table
      filterMode: or
      filters:
        - {id: f1, prop: status, op: is, value: new}
        - {id: f2, prop: status, op: is, value: to-review}
        - {id: f3, prop: status, op: is, value: ready-to-apply}
        - {id: f4, prop: status, op: is, value: tailoring}
      sorts:
        - {prop: nextActionDate, dir: asc}
        - {prop: title, dir: asc}
      properties: [role, status, nextAction, nextActionDate, priority, evidenceStatus, relatedMaterials]
      frozen: 1
    - id: v2
      name: "Ranked Table"
      type: table
      sorts:
        - {prop: estimatedSalaryRange, dir: desc}
      properties: [role, compensationSignal, estimatedSalaryRange, fitScore, priority, status, rejectionAnalysis, companyTier, workMode, resumeAngle, risks]
    - id: v3
      name: "By Priority"
      type: board
      groupBy: priority
      groupOrder: [high, "", medium, low]
      properties: [role, compensationSignal, estimatedSalaryRange, fitScore, status, rejectionAnalysis, companyTier, workMode, nextAction]
    - id: v4
      name: "Pipeline by Status"
      type: board
      groupBy: status
      groupOrder: [new, ready-to-apply, to-review, applied, interviewing, rejected, offer, archived, stalled, "", tailoring]
      groupHidden: [new, ready-to-apply, to-review, "", tailoring]
      properties: [role, stageDetail, priority, fitScore, appliedDate, nextAction, compensationSignal, estimatedSalaryRange, lastUpdated]
    - id: v5
      name: "Pipeline Heat"
      type: board
      filterMode: and
      filters:
        - {id: f1, prop: status, op: isNot, value: rejected}
        - {id: f2, prop: status, op: isNot, value: archived}
        - {id: f3, prop: status, op: isNot, value: posting-closed}
        - {id: f4, prop: status, op: isNot, value: hiring-paused}
        - {id: f5, prop: status, op: isNot, value: not-pursued}
        - {id: f6, prop: status, op: isNot, value: ghosted}
      sorts:
        - {prop: appliedDate, dir: asc}
      groupBy: pipelineTemperature
      groupOrder: [cold, cooling, warm, hot, ""]
      properties: [fitScore, appliedDate]
    - id: v6
      name: "Rejections by Stage"
      type: board
      filterMode: and
      filters:
        - {id: f1, prop: status, op: is, value: rejected}
      groupBy: stageDetail
      properties: [role, stageDetail, rejectionAnalysis, fitScore, appliedDate, lastUpdated]
    - id: v7
      name: "All records"
      type: table
      sorts:
        - {prop: title, dir: asc}
      properties: [role, status, stageDetail, appliedDate, nextAction, nextActionDate, followUpDue, location, evidenceStatus, evidenceLink, relatedMaterials]
      wrap: true
    - id: v8
      name: "Active applications"
      type: table
      filterMode: or
      filters:
        - {id: f1, prop: status, op: is, value: applied}
        - {id: f2, prop: status, op: is, value: in-review}
        - {id: f3, prop: status, op: is, value: interviewing}
        - {id: f4, prop: status, op: is, value: offer}
      sorts:
        - {prop: nextActionDate, dir: asc}
        - {prop: appliedDate, dir: desc}
      properties: [status, role, appliedDate, fitScore, stageDetail, nextActionDate, evidenceStatus, evidenceLink]
      wrap: true
    - id: v9
      name: "Follow-ups due"
      type: table
      filterMode: and
      filters:
        - {id: f1, prop: nextActionDate, op: notEmpty, value: null}
        - {id: f2, prop: nextActionDate, op: lte, relative: today}
        - {id: f3, prop: status, op: isNot, value: rejected}
        - {id: f4, prop: status, op: isNot, value: archived}
      sorts:
        - {prop: nextActionDate, dir: asc}
      properties: [role, status, nextActionDate, nextAction, evidenceStatus, evidenceLink]
    - id: v10
      name: "Needs verification"
      type: table
      filterMode: and
      filters:
        - {id: f1, prop: evidenceStatus, op: is, value: needs-verification}
      sorts:
        - {prop: nextActionDate, dir: asc}
        - {prop: title, dir: asc}
      properties: [role, status, stageDetail, appliedDate, evidenceStatus, evidenceLink, risks, notes]
      wrap: true
---

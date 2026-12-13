#!/usr/bin/env node
import 'source-map-support/register';
import * as cdk from 'aws-cdk-lib';
import { AwsSolutionsChecks } from 'cdk-nag';
import { StatelessStack } from '../infrastructure/toolchain/stateless-stack';
import { TOOLCHAIN_ENVIRONMENT } from '@orcabus/platform-cdk-constructs/deployment-stack-pipeline';
const app = new cdk.App();
cdk.Validations.of(app).addPlugins(new AwsSolutionsChecks(app));

const deployMode = app.node.tryGetContext('deployMode');
if (!deployMode) {
  throw new Error("deployMode is required in context (e.g. '-c deployMode=stateless')");
}

// Only a stateless pipeline exists so far. Add a stateful one when the core has stateful
// infrastructure, such as a database cache.
if (deployMode === 'stateless') {
  new StatelessStack(app, 'OrcaBusStatelessFileManagerV2Stack', {
    env: TOOLCHAIN_ENVIRONMENT,
  });
} else {
  throw new Error("Invalid 'deployMode` set in the context");
}

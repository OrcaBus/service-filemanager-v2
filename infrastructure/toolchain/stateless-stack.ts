import * as cdk from 'aws-cdk-lib';
import { Construct } from 'constructs';
import { DeploymentStackPipeline } from '@orcabus/platform-cdk-constructs/deployment-stack-pipeline';
import { getStackProps } from '../stage/config';
import { FileManagerV2Stack } from '../stage/deployment-stack';

export class StatelessStack extends cdk.Stack {
  constructor(scope: Construct, id: string, props?: cdk.StackProps) {
    super(scope, id, props);

    // CodeBuild has no Rust toolchain, so install one for the app's checks and tests.
    const rustBuildSpec = {
      phases: {
        install: {
          commands: [
            "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --component rustfmt,clippy",
            'source $HOME/.cargo/env',
          ],
        },
      },
    };

    const pipeline = new DeploymentStackPipeline(this, 'DeploymentPipeline', {
      // Temporarily deploys `init` to BETA before it's merged. Change back to `main` when merging.
      githubBranch: 'init',
      githubRepo: 'service-filemanager-v2',
      stack: FileManagerV2Stack,
      stackName: 'FileManagerV2Stack',
      stackConfig: {
        beta: getStackProps('BETA'),
        gamma: getStackProps('GAMMA'),
        prod: getStackProps('PROD'),
      },
      pipelineName: 'OrcaBus-StatelessFileManagerV2',
      cdkSynthCmd: ['pnpm install --frozen-lockfile --ignore-scripts', 'pnpm cdk-stateless synth'],
      unitAppTestConfig: {
        command: ['cd app && make install && make check && make test'],
        partialBuildSpec: rustBuildSpec,
      },
    });

    // The pipeline's roles, buckets, keys and projects come from the platform construct
    for (const id of [
      'AwsSolutions-IAM4',
      'AwsSolutions-IAM5',
      'AwsSolutions-S1',
      'AwsSolutions-KMS5',
      'AwsSolutions-CB3',
    ]) {
      cdk.Validations.of(pipeline).acknowledge({ id, reason: 'Allow CDK Pipeline' });
    }
  }
}
